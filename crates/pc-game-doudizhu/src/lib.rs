//! 斗地主: three players, one deck. Each gets 17 cards; three go face down as
//! 底牌. Players bid 1–3 points in turn (a 3 ends the bidding; if nobody bids
//! the cards are redealt). The highest bidder becomes 地主, takes the 底牌
//! (shown to everyone) and leads; the two 农民 play together. The deal ends as
//! soon as someone goes out.
//!
//! Scoring: unit = bid × 2^(bombs + rockets played) × 2 for 春天 (the farmers
//! never played) or 反春 (the landlord played only the opening lead). The
//! landlord wins or loses 2 units, each farmer 1.

pub mod rules;

use pc_climbing::{
    PassRecord,    climbing_query, heuristic_choose, search_move, sort_for_hints, Combo, ComboKind, ComboRules, Knowledge,
    Planner, QueryCtx, Situation, TableAct, Teams, TrickEvent, TrickPlay,
};
use pc_core::card::{build_deck, ACE, BIG_JOKER, LITTLE_JOKER, TWO};
use pc_core::{
    illegal, random_index, shuffle, Bot, Card, Game, GameMeta, Level, LlmContext, LlmOption, Outcome, Rng, RuleError, Seat,
};
use rand::Rng as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ts_rs::TS;

pub use rules::Rules;

pub const PLAYERS: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "DdzOptions")]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// Number of deals in a match.
    pub rounds: u8,
}

impl Default for Options {
    fn default() -> Self {
        Options { rounds: 5 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "DdzAction")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    /// 叫分: 1–3, or 0 for 不叫.
    Bid { points: u8 },
    Play { combo: Combo },
    Pass,
    Next,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "DdzPhase")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Phase {
    Bidding,
    Playing,
    RoundOver { ready: Vec<bool> },
    MatchOver,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "DdzRoundResult")]
#[serde(rename_all = "camelCase")]
pub struct RoundResult {
    pub landlord: Seat,
    pub landlord_won: bool,
    pub bid: u8,
    pub bombs: u8,
    pub spring: bool,
    pub multiplier: u32,
    pub deltas: Vec<i64>,
    pub leftovers: Vec<Vec<Card>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export, rename = "DdzEvent")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    Deal { round: u8, first_bidder: Seat },
    Bid { seat: Seat, points: u8 },
    /// Nobody bid: the cards are shuffled and dealt again.
    Redeal,
    Landlord { seat: Seat, bid: u8, kitty: Vec<Card> },
    Trick { event: TrickEvent },
    RoundOver { result: RoundResult },
    MatchOver { scores: Vec<i64> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub opts: Options,
    pub round: u8,
    pub scores: Vec<i64>,
    pub phase: Phase,
    pub trick: TrickPlay,
    pub kitty: Vec<Card>,
    pub landlord: Option<Seat>,
    /// Each seat's bid this deal (`Some(0)` = 不叫).
    pub bids: Vec<Option<u8>>,
    pub bid_turn: Seat,
    pub first_bidder: Seat,
    pub bombs: u8,
    /// Number of plays (not passes) per seat, for 春天 / 反春.
    pub plays: Vec<u16>,
    pub last_result: Option<RoundResult>,
}

impl State {
    fn high_bid(&self) -> (u8, Option<Seat>) {
        let mut best = (0, None);
        for (s, b) in self.bids.iter().enumerate() {
            if let Some(b) = *b {
                if b > best.0 {
                    best = (b, Some(s as Seat));
                }
            }
        }
        best
    }

    fn multiplier(&self) -> u32 {
        1 << self.bombs.min(20)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export, rename = "DdzView")]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub me: Option<Seat>,
    pub opts: Options,
    pub round: u8,
    pub scores: Vec<i64>,
    pub phase: Phase,
    pub hand: Vec<Card>,
    pub hand_counts: Vec<usize>,
    pub landlord: Option<Seat>,
    /// 底牌: shown once the landlord is known.
    pub kitty: Vec<Card>,
    pub bids: Vec<Option<u8>>,
    pub bid_turn: Seat,
    /// Highest bid so far.
    pub bid: u8,
    pub bombs: u8,
    /// Current multiplier from bombs (before 春天).
    pub multiplier: u32,
    pub turn: Seat,
    pub last: Option<(Seat, Combo)>,
    pub passes: u8,
    pub table: Vec<Option<TableAct>>,
    pub finished: Vec<Seat>,
    pub played: Vec<Card>,
    /// Public record of passes this deal (what each pass declined).
    pub pass_log: Vec<PassRecord>,
    pub last_result: Option<RoundResult>,
}

impl View {
    pub fn teams(&self) -> Teams {
        self.landlord.map(Teams::Landlord).unwrap_or(Teams::None)
    }
}

pub struct DouDiZhu;

fn start_round(state: &mut State, rng: &mut Rng) -> Event {
    let mut deck = build_deck(1, true);
    shuffle(&mut deck, rng);
    let hands: Vec<Vec<Card>> = deck[..51].chunks(17).map(<[Card]>::to_vec).collect();
    state.kitty = deck[51..].to_vec();
    state.kitty.sort();
    state.trick = TrickPlay::new(hands, state.first_bidder, false);
    state.landlord = None;
    state.bids = vec![None; PLAYERS];
    state.bid_turn = state.first_bidder;
    state.bombs = 0;
    state.plays = vec![0; PLAYERS];
    state.phase = Phase::Bidding;
    Event::Deal { round: state.round, first_bidder: state.first_bidder }
}

fn finish_bidding(state: &mut State, rng: &mut Rng) -> Vec<Event> {
    let (bid, who) = state.high_bid();
    let Some(landlord) = who else {
        state.first_bidder = (state.first_bidder + 1) % PLAYERS as Seat;
        return vec![Event::Redeal, start_round(state, rng)];
    };
    state.landlord = Some(landlord);
    let hand = &mut state.trick.hands[landlord as usize];
    hand.extend_from_slice(&state.kitty);
    hand.sort();
    state.trick.turn = landlord;
    state.phase = Phase::Playing;
    vec![Event::Landlord { seat: landlord, bid, kitty: state.kitty.clone() }]
}

fn finish_round(state: &mut State) -> Vec<Event> {
    let landlord = state.landlord.expect("playing has a landlord");
    let winner = state.trick.finished[0];
    let landlord_won = winner == landlord;
    let farmer_plays: u16 = (0..PLAYERS).filter(|&s| s != landlord as usize).map(|s| state.plays[s]).sum();
    let spring = if landlord_won { farmer_plays == 0 } else { state.plays[landlord as usize] <= 1 };
    let (bid, _) = state.high_bid();
    let multiplier = state.multiplier() * if spring { 2 } else { 1 };
    let unit = bid as i64 * multiplier as i64;
    let sign = if landlord_won { 1 } else { -1 };
    let deltas: Vec<i64> =
        (0..PLAYERS).map(|s| if s == landlord as usize { 2 * unit * sign } else { -unit * sign }).collect();
    for (s, d) in deltas.iter().enumerate() {
        state.scores[s] += d;
    }
    let result = RoundResult {
        landlord,
        landlord_won,
        bid,
        bombs: state.bombs,
        spring,
        multiplier,
        deltas,
        leftovers: state.trick.hands.clone(),
    };
    state.last_result = Some(result.clone());
    let mut events = vec![Event::RoundOver { result }];
    if state.round >= state.opts.rounds {
        state.phase = Phase::MatchOver;
        events.push(Event::MatchOver { scores: state.scores.clone() });
    } else {
        state.phase = Phase::RoundOver { ready: vec![false; PLAYERS] };
    }
    events
}

impl Game for DouDiZhu {
    type Options = Options;
    type State = State;
    type View = View;
    type Action = Action;
    type Event = Event;

    fn meta() -> GameMeta {
        GameMeta {
            id: "doudizhu".into(),
            name_zh: "斗地主".into(),
            name_en: "Dou Di Zhu".into(),
            min_players: 3,
            max_players: 3,
            default_players: 3,
            teams: true,
        }
    }

    fn setup(opts: &Options, players: usize, rng: &mut Rng) -> Result<State, RuleError> {
        if players != PLAYERS {
            return Err(RuleError::BadInput("斗地主 needs exactly 3 players".into()));
        }
        if opts.rounds == 0 {
            return Err(RuleError::BadInput("rounds must be at least 1".into()));
        }
        let mut state = State {
            opts: opts.clone(),
            round: 1,
            scores: vec![0; PLAYERS],
            phase: Phase::Bidding,
            trick: TrickPlay::new(vec![Vec::new(); PLAYERS], 0, false),
            kitty: Vec::new(),
            landlord: None,
            bids: vec![None; PLAYERS],
            bid_turn: 0,
            first_bidder: random_index(rng, PLAYERS) as Seat,
            bombs: 0,
            plays: vec![0; PLAYERS],
            last_result: None,
        };
        start_round(&mut state, rng);
        Ok(state)
    }

    fn to_act(state: &State) -> Vec<Seat> {
        match &state.phase {
            Phase::Bidding => vec![state.bid_turn],
            Phase::Playing => vec![state.trick.turn],
            Phase::RoundOver { ready } => (0..PLAYERS as Seat).filter(|&s| !ready[s as usize]).collect(),
            Phase::MatchOver => vec![],
        }
    }

    fn view(state: &State, viewer: Option<Seat>) -> View {
        let t = &state.trick;
        View {
            me: viewer,
            opts: state.opts.clone(),
            round: state.round,
            scores: state.scores.clone(),
            phase: state.phase.clone(),
            hand: viewer.and_then(|s| t.hands.get(s as usize)).cloned().unwrap_or_default(),
            hand_counts: t.hands.iter().map(Vec::len).collect(),
            landlord: state.landlord,
            kitty: if state.landlord.is_some() { state.kitty.clone() } else { Vec::new() },
            bids: state.bids.clone(),
            bid_turn: state.bid_turn,
            bid: state.high_bid().0,
            bombs: state.bombs,
            multiplier: state.multiplier(),
            turn: t.turn,
            last: t.last.clone(),
            passes: t.passes,
            table: t.table.clone(),
            finished: t.finished.clone(),
            played: t.played.clone(),
            pass_log: t.pass_log.clone(),
            last_result: state.last_result.clone(),
        }
    }

    fn apply(state: &mut State, seat: Seat, action: &Action, rng: &mut Rng) -> Result<Vec<Event>, RuleError> {
        if seat as usize >= PLAYERS {
            return Err(RuleError::NotYourTurn);
        }
        match (&mut state.phase, action) {
            (Phase::Bidding, Action::Bid { points }) => {
                if seat != state.bid_turn {
                    return Err(RuleError::NotYourTurn);
                }
                let (high, _) = state.high_bid();
                if *points > 3 || (*points != 0 && *points <= high) {
                    return Err(illegal(format!("bid must be 0 (pass) or {}..=3", high + 1)));
                }
                state.bids[seat as usize] = Some(*points);
                let mut events = vec![Event::Bid { seat, points: *points }];
                if *points == 3 || state.bids.iter().all(Option::is_some) {
                    events.extend(finish_bidding(state, rng));
                } else {
                    state.bid_turn = (seat + 1) % PLAYERS as Seat;
                }
                Ok(events)
            }
            (Phase::Playing, Action::Play { combo }) => {
                let evs = state.trick.play(seat, combo, &Rules)?;
                state.plays[seat as usize] += 1;
                if matches!(combo.kind, ComboKind::Bomb | ComboKind::JokerBomb) {
                    state.bombs += 1;
                }
                let mut events: Vec<Event> = evs.into_iter().map(|event| Event::Trick { event }).collect();
                if !state.trick.finished.is_empty() {
                    events.extend(finish_round(state));
                }
                Ok(events)
            }
            (Phase::Playing, Action::Pass) => {
                let evs = state.trick.pass(seat)?;
                Ok(evs.into_iter().map(|event| Event::Trick { event }).collect())
            }
            (Phase::RoundOver { ready }, Action::Next) => {
                ready[seat as usize] = true;
                if ready.iter().all(|&r| r) {
                    state.round += 1;
                    state.first_bidder = (state.first_bidder + 1) % PLAYERS as Seat;
                    return Ok(vec![start_round(state, rng)]);
                }
                Ok(vec![])
            }
            _ => Err(illegal("action not allowed in this phase")),
        }
    }

    fn outcome(state: &State) -> Option<Outcome> {
        if state.phase != Phase::MatchOver {
            return None;
        }
        let mut ranking: Vec<Seat> = (0..PLAYERS as Seat).collect();
        ranking.sort_by_key(|&s| std::cmp::Reverse(state.scores[s as usize]));
        Some(Outcome { scores: state.scores.clone(), ranking, summary: format!("{} 局结束", state.round) })
    }

    fn hands(state: &State) -> Vec<Vec<Card>> {
        state.trick.hands.clone()
    }

    fn bot(level: Level) -> Box<dyn Bot<Self>> {
        Box::new(DdzBot { level })
    }

    fn query(view: &View, query: &Value) -> Result<Value, RuleError> {
        let ctx = QueryCtx {
            hand: &view.hand,
            last: view.last.as_ref().map(|(_, c)| c),
            played: &view.played,
            deck: build_deck(1, true),
        };
        climbing_query(&Rules, ctx, query)
    }

    fn llm_context(view: &View, seat: Seat) -> Option<LlmContext> {
        if view.me != Some(seat) {
            return None;
        }
        let options: Vec<LlmOption> = match view.phase {
            Phase::Bidding if view.bid_turn == seat => std::iter::once(0)
                .chain(view.bid + 1..=3)
                .map(|p| LlmOption {
                    label: if p == 0 { "不叫".into() } else { format!("叫 {p} 分") },
                    action: json!(Action::Bid { points: p }),
                })
                .collect(),
            Phase::Playing if view.turn == seat => {
                let mut plays = Rules.responses(&view.hand, view.last.as_ref().map(|(_, c)| c));
                sort_for_hints(&Rules, &mut plays);
                let mut opts: Vec<LlmOption> = plays
                    .into_iter()
                    .take(60)
                    .map(|c| LlmOption { label: describe(&c), action: json!(Action::Play { combo: c }) })
                    .collect();
                if view.last.is_some() {
                    opts.insert(0, LlmOption { label: "不出 (pass)".into(), action: json!(Action::Pass) });
                }
                opts
            }
            _ => return None,
        };
        let role = |s: usize| match view.landlord {
            Some(l) if l as usize == s => "地主",
            Some(_) => "农民",
            None => "未定",
        };
        let counts: Vec<String> = view
            .hand_counts
            .iter()
            .enumerate()
            .map(|(s, c)| format!("座位{s}({}{}): {c}张", role(s), if s as Seat == seat { ",你" } else { "" }))
            .collect();
        Some(LlmContext {
            rules: RULES_PRIMER.into(),
            situation: format!(
                "你是座位{seat}（{}）。当前叫分 {}，倍数 ×{}。\n你的手牌: {}\n底牌: {}\n各家剩余: {}\n桌面最大牌: {}\n已出的牌: {}",
                role(seat as usize),
                view.bid,
                view.multiplier,
                cards_str(&view.hand),
                cards_str(&view.kitty),
                counts.join(", "),
                view.last.as_ref().map(|(s, c)| format!("座位{s} 出 {}", describe(c))).unwrap_or("无（你领出）".into()),
                cards_str(&view.played),
            ),
            options,
        })
    }
}

const RULES_PRIMER: &str = "斗地主：三人一副牌，叫分最高者为地主，拿走三张底牌并先出，两名农民合作。\
牌序 3<4<…<K<A<2<小王<大王。牌型：单张、对子、三张、三带一/三带二、顺子(≥5张,不含2和王)、连对(≥3对)、\
飞机(连续三张,可带同数量单/对)、四带二(两单或两对)、炸弹(四张同点)、王炸(大小王,最大)。\
跟牌须同牌型同张数更大，或用炸弹；炸弹、王炸使分数翻倍。先出完的一方获胜。";

fn cards_str(cards: &[Card]) -> String {
    cards.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" ")
}

pub fn describe(c: &Combo) -> String {
    format!("{:?}: {}", c.kind, cards_str(&c.cards))
}

/// Hand strength for bidding: high cards and bombs, minus how many turns the
/// hand needs to empty.
pub fn bid_score(hand: &[Card]) -> f32 {
    let count = |r: u8| hand.iter().filter(|c| c.rank == r).count();
    let mut s = 0.0;
    let (lj, bj) = (count(LITTLE_JOKER), count(BIG_JOKER));
    s += if lj + bj == 2 { 3.0 } else { bj as f32 * 1.5 + lj as f32 };
    s += count(TWO) as f32 * 0.9 + count(ACE) as f32 * 0.35;
    s += (3..=14u8).filter(|&r| count(r) == 4).count() as f32 * 2.0;
    let cost = Planner::new(&Rules).cost(hand);
    s + (7.0 - cost) * 0.6
}

pub struct DdzBot {
    pub level: Level,
}

impl DdzBot {
    fn bid(&self, view: &View, rng: &mut Rng) -> u8 {
        let mut score = bid_score(&view.hand);
        if self.level == Level::Easy {
            score += rng.gen_range(-1.5..1.5);
        }
        let want = if score >= 7.0 {
            3
        } else if score >= 5.5 {
            2
        } else if score >= 4.0 {
            1
        } else {
            0
        };
        if want > view.bid {
            want
        } else {
            0
        }
    }
}

impl Bot<DouDiZhu> for DdzBot {
    fn decide(&mut self, view: &View, seat: Seat, rng: &mut Rng) -> Action {
        match view.phase {
            Phase::Bidding => Action::Bid { points: self.bid(view, rng) },
            Phase::RoundOver { .. } | Phase::MatchOver => Action::Next,
            Phase::Playing => {
                if view.me != Some(seat) || view.turn != seat {
                    return Action::Pass;
                }
                let teams = view.teams();
                let sit = Situation {
                    me: seat,
                    hand: &view.hand,
                    last: view.last.as_ref().map(|(s, c)| (*s, c)),
                    hand_counts: &view.hand_counts,
                    finished: &view.finished,
                    teams,
                    close: 3,
                    follow_threshold: None,
                };
                let heuristic = heuristic_choose(&Rules, &sit, self.level, rng);
                // Arena tuning: search (anchored on the heuristic, heuristic rollouts)
                // only helps once the hand is small; earlier it costs points.
                let small = view.hand.len() <= 10;
                let searched = (matches!(self.level, Level::Hard | Level::Master) && small).then(|| {
                    // The 底牌 are public and sit in the landlord's hand until played.
                    let known = view
                        .landlord
                        .map(|l| view.kitty.iter().map(|&c| (l, c)).collect())
                        .unwrap_or_default();
                    let knowledge = Knowledge {
                        me: seat,
                        deck: build_deck(1, true),
                        my_hand: &view.hand,
                        played: &view.played,
                        hand_counts: &view.hand_counts,
                        known,
                        passes: &view.pass_log,
                        teams,
                    };
                    let trick = TrickPlay {
                        hands: vec![Vec::new(); PLAYERS],
                        turn: view.turn,
                        last: view.last.clone(),
                        passes: view.passes,
                        finished: view.finished.clone(),
                        table: view.table.clone(),
                        played: view.played.clone(),
                        pass_log: view.pass_log.clone(),
                        partner_takes_lead: false,
                    };
                    search_move(&Rules, &trick, teams, &knowledge, self.level, &heuristic, true, true, rng)
                });
                match searched.flatten().unwrap_or(heuristic) {
                    Some(combo) => Action::Play { combo },
                    None => Action::Pass,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::{cards, rng_from_seed};

    fn random_action(view: &View, rng: &mut Rng) -> Action {
        match view.phase {
            Phase::Bidding => {
                let options: Vec<u8> = std::iter::once(0).chain(view.bid + 1..=3).collect();
                Action::Bid { points: options[random_index(rng, options.len())] }
            }
            Phase::Playing => {
                let plays = Rules.responses(&view.hand, view.last.as_ref().map(|(_, c)| c));
                if view.last.is_some() && (plays.is_empty() || rng.gen_bool(0.3)) {
                    Action::Pass
                } else {
                    Action::Play { combo: plays[random_index(rng, plays.len())].clone() }
                }
            }
            _ => Action::Next,
        }
    }

    #[test]
    fn random_and_bot_play_terminates_and_conserves_cards() {
        for seed in 0..60u64 {
            let mut rng = rng_from_seed(seed);
            let mut state = DouDiZhu::setup(&Options { rounds: 3 }, 3, &mut rng).unwrap();
            let mut steps = 0;
            while DouDiZhu::outcome(&state).is_none() {
                for seat in DouDiZhu::to_act(&state) {
                    let view = DouDiZhu::view(&state, Some(seat));
                    // Other seats' views never contain my cards.
                    for other in 0..3u8 {
                        let v = DouDiZhu::view(&state, Some(other));
                        assert_eq!(v.hand, state.trick.hands[other as usize]);
                    }
                    let action = if seat as u64 % 2 == seed % 2 {
                        random_action(&view, &mut rng)
                    } else {
                        let level = [Level::Easy, Level::Normal, Level::Hard][(seed % 3) as usize];
                        DouDiZhu::bot(level).decide(&view, seat, &mut rng)
                    };
                    DouDiZhu::apply(&mut state, seat, &action, &mut rng)
                        .unwrap_or_else(|e| panic!("seed {seed}: {action:?}: {e}"));
                    if state.phase == Phase::Playing {
                        let held: usize = state.trick.hands.iter().map(Vec::len).sum();
                        assert_eq!(held + state.trick.played.len(), 54, "seed {seed}");
                    }
                }
                steps += 1;
                assert!(steps < 5000, "seed {seed}: no progress");
            }
            let out = DouDiZhu::outcome(&state).unwrap();
            assert_eq!(out.scores.iter().sum::<i64>(), 0, "zero-sum");
        }
    }

    #[test]
    fn bidding_rules() {
        let mut rng = rng_from_seed(1);
        let mut s = DouDiZhu::setup(&Options::default(), 3, &mut rng).unwrap();
        let first = s.bid_turn;
        assert_eq!(DouDiZhu::apply(&mut s, (first + 1) % 3, &Action::Bid { points: 1 }, &mut rng).unwrap_err(), RuleError::NotYourTurn);
        assert!(DouDiZhu::apply(&mut s, first, &Action::Bid { points: 4 }, &mut rng).is_err());
        DouDiZhu::apply(&mut s, first, &Action::Bid { points: 2 }, &mut rng).unwrap();
        assert!(DouDiZhu::apply(&mut s, (first + 1) % 3, &Action::Bid { points: 1 }, &mut rng).is_err(), "must outbid");
        // 3 ends the bidding at once; landlord takes the kitty and leads.
        let kitty = s.kitty.clone();
        let evs = DouDiZhu::apply(&mut s, (first + 1) % 3, &Action::Bid { points: 3 }, &mut rng).unwrap();
        assert!(matches!(evs.last(), Some(Event::Landlord { bid: 3, .. })));
        let l = (first + 1) % 3;
        assert_eq!(s.landlord, Some(l));
        assert_eq!(s.trick.hands[l as usize].len(), 20);
        assert!(kitty.iter().all(|c| s.trick.hands[l as usize].contains(c)));
        assert_eq!(DouDiZhu::to_act(&s), vec![l]);
        assert_eq!(DouDiZhu::view(&s, Some((l + 1) % 3)).kitty, kitty, "底牌 are public");
    }

    #[test]
    fn nobody_bids_redeals() {
        let mut rng = rng_from_seed(2);
        let mut s = DouDiZhu::setup(&Options::default(), 3, &mut rng).unwrap();
        let first = s.bid_turn;
        assert!(DouDiZhu::view(&s, Some(0)).kitty.is_empty(), "底牌 hidden while bidding");
        for i in 0..3 {
            let evs = DouDiZhu::apply(&mut s, (first + i) % 3, &Action::Bid { points: 0 }, &mut rng).unwrap();
            if i == 2 {
                assert!(matches!(evs[1], Event::Redeal));
            }
        }
        assert_eq!(s.phase, Phase::Bidding);
        assert_eq!(s.bid_turn, (first + 1) % 3, "next player bids first after a redeal");
    }

    #[test]
    fn scoring_with_bombs_and_spring() {
        let mut rng = rng_from_seed(3);
        let mut s = DouDiZhu::setup(&Options { rounds: 1 }, 3, &mut rng).unwrap();
        // Rig: landlord 0 with a bomb and one single; farmers hold the rest.
        s.trick = TrickPlay::new(vec![cards("9S 9H 9D 9C 3S"), cards("4S 5S"), cards("6S 7S")], 0, false);
        s.landlord = Some(0);
        s.bids = vec![Some(2), Some(0), Some(0)];
        s.phase = Phase::Playing;
        let bomb = Rules.classify(&cards("9S 9H 9D 9C")).remove(0);
        DouDiZhu::apply(&mut s, 0, &Action::Play { combo: bomb }, &mut rng).unwrap();
        DouDiZhu::apply(&mut s, 1, &Action::Pass, &mut rng).unwrap();
        DouDiZhu::apply(&mut s, 2, &Action::Pass, &mut rng).unwrap();
        let single = Rules.classify(&cards("3S")).remove(0);
        let evs = DouDiZhu::apply(&mut s, 0, &Action::Play { combo: single }, &mut rng).unwrap();
        let Some(Event::RoundOver { result }) = evs.iter().find(|e| matches!(e, Event::RoundOver { .. })) else { panic!() };
        // bid 2 × bomb 2 × 春天 2 = 8 per farmer.
        assert!(result.landlord_won && result.spring);
        assert_eq!(result.multiplier, 4);
        assert_eq!(result.deltas, vec![16, -8, -8]);
        assert!(DouDiZhu::outcome(&s).is_some());
    }

    #[test]
    fn bot_bids_strong_hands() {
        let strong = cards("LJ BJ 2S 2H 2D AS AH KS KH QS QH JS JH TS 9S 8S 7S");
        let weak = cards("3S 3H 4D 5C 6S 7H 8D 9C TS JH QD KC 4S 5H 6D 8C 9H");
        assert!(bid_score(&strong) > bid_score(&weak));
        let mut rng = rng_from_seed(4);
        let mut s = DouDiZhu::setup(&Options::default(), 3, &mut rng).unwrap();
        let seat = s.bid_turn;
        s.trick.hands[seat as usize] = strong;
        let v = DouDiZhu::view(&s, Some(seat));
        assert_eq!(DouDiZhu::bot(Level::Normal).decide(&v, seat, &mut rng), Action::Bid { points: 3 });
        s.trick.hands[seat as usize] = weak;
        let v = DouDiZhu::view(&s, Some(seat));
        assert_eq!(DouDiZhu::bot(Level::Normal).decide(&v, seat, &mut rng), Action::Bid { points: 0 });
    }

    #[test]
    fn helpers() {
        let mut rng = rng_from_seed(5);
        assert!(DouDiZhu::setup(&Options::default(), 4, &mut rng).is_err());
        assert!(DouDiZhu::setup(&Options { rounds: 0 }, 3, &mut rng).is_err());
        let s = DouDiZhu::setup(&Options::default(), 3, &mut rng).unwrap();
        let v = DouDiZhu::view(&s, Some(s.bid_turn));
        let ctx = DouDiZhu::llm_context(&v, s.bid_turn).unwrap();
        assert_eq!(ctx.options.len(), 4, "不叫 + 1/2/3");
        assert!(DouDiZhu::llm_context(&v, (s.bid_turn + 1) % 3).is_none());
        assert!(DouDiZhu::query(&v, &json!({"type": "counter"})).is_ok());
        assert_eq!(DouDiZhu::hands(&s).len(), 3);
        assert_eq!(DouDiZhu::meta().id, "doudizhu");
    }
}
