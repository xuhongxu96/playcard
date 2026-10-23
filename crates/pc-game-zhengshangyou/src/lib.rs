//! 争上游: every player for themselves; first to shed all cards is 上游.
//! A match is several deals; each deal scores by finishing place.

pub mod rules;

use pc_climbing::{
    search_move, Knowledge, QueryCtx,climbing_query, heuristic_choose, Combo, ComboRules, Situation, TableAct, TrickEvent, TrickPlay};
use pc_core::card::build_deck;
use pc_core::{illegal, Bot, Card, Game, GameMeta, Level, LlmContext, LlmOption, Outcome, Rng, RuleError, Seat, Suit};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ts_rs::TS;

pub use rules::{Kicker, Options, Rules};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "ZsyAction")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    Play { combo: Combo },
    Pass,
    /// Ready for the next deal.
    Next,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export, rename = "ZsyEvent")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    Deal { round: u8, leader: Seat },
    Trick { event: TrickEvent },
    RoundOver { result: RoundResult },
    MatchOver { scores: Vec<i64> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "ZsyRoundResult")]
#[serde(rename_all = "camelCase")]
pub struct RoundResult {
    pub ranking: Vec<Seat>,
    pub deltas: Vec<i64>,
    /// Cards still in each hand when the deal ended.
    pub leftovers: Vec<Vec<Card>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "ZsyPhase")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Phase {
    Playing,
    RoundOver { ready: Vec<bool> },
    MatchOver,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub opts: Options,
    pub round: u8,
    pub scores: Vec<i64>,
    pub phase: Phase,
    pub trick: TrickPlay,
    pub last_result: Option<RoundResult>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export, rename = "ZsyView")]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub me: Option<Seat>,
    pub opts: Options,
    pub round: u8,
    pub scores: Vec<i64>,
    pub phase: Phase,
    pub hand: Vec<Card>,
    pub hand_counts: Vec<usize>,
    pub turn: Seat,
    pub last: Option<(Seat, Combo)>,
    /// Consecutive passes since `last` was played.
    pub passes: u8,
    pub table: Vec<Option<TableAct>>,
    pub finished: Vec<Seat>,
    pub played: Vec<Card>,
    pub last_result: Option<RoundResult>,
}

pub struct ZhengShangYou;

fn deal(opts: &Options, n: usize, rng: &mut Rng) -> Vec<Vec<Card>> {
    let mut deck = build_deck(opts.decks as usize, true);
    deck.shuffle(rng);
    let mut hands = vec![Vec::new(); n];
    for (i, c) in deck.into_iter().enumerate() {
        hands[i % n].push(c);
    }
    hands
}

fn start_round(state: &mut State, leader: Option<Seat>, rng: &mut Rng) -> Event {
    let n = state.scores.len();
    let hands = deal(&state.opts, n, rng);
    let leader = leader.unwrap_or_else(|| {
        let heart3 = Card::new(3, Suit::Hearts);
        if state.opts.heart_three_leads {
            hands.iter().position(|h| h.contains(&heart3)).unwrap_or(0) as Seat
        } else {
            rand::Rng::gen_range(rng, 0..n) as Seat
        }
    });
    state.trick = TrickPlay::new(hands, leader, false);
    state.phase = Phase::Playing;
    Event::Deal { round: state.round, leader }
}

fn finish_round(state: &mut State) -> Vec<Event> {
    let n = state.scores.len();
    let t = &mut state.trick;
    let mut ranking = t.finished.clone();
    let rest: Vec<Seat> = (0..n as Seat).filter(|s| !ranking.contains(s)).collect();
    ranking.extend(rest);
    let mut deltas = vec![0i64; n];
    for (place, &s) in ranking.iter().enumerate() {
        deltas[s as usize] = n as i64 - 1 - 2 * place as i64;
    }
    for (s, d) in deltas.iter().enumerate() {
        state.scores[s] += d;
    }
    let result = RoundResult { ranking, deltas, leftovers: t.hands.clone() };
    state.last_result = Some(result.clone());
    let mut events = vec![Event::RoundOver { result }];
    if state.round >= state.opts.rounds {
        state.phase = Phase::MatchOver;
        events.push(Event::MatchOver { scores: state.scores.clone() });
    } else {
        state.phase = Phase::RoundOver { ready: vec![false; n] };
    }
    events
}

impl Game for ZhengShangYou {
    type Options = Options;
    type State = State;
    type View = View;
    type Action = Action;
    type Event = Event;

    fn meta() -> GameMeta {
        GameMeta {
            id: "zhengshangyou".into(),
            name_zh: "争上游".into(),
            name_en: "Zheng Shang You".into(),
            min_players: 2,
            max_players: 6,
            default_players: 4,
            teams: false,
        }
    }

    fn setup(opts: &Options, players: usize, rng: &mut Rng) -> Result<State, RuleError> {
        if !(2..=6).contains(&players) {
            return Err(RuleError::BadInput("争上游 needs 2–6 players".into()));
        }
        if !(1..=2).contains(&opts.decks) || opts.rounds == 0 {
            return Err(RuleError::BadInput("decks must be 1 or 2, rounds ≥ 1".into()));
        }
        let mut state = State {
            opts: opts.clone(),
            round: 1,
            scores: vec![0; players],
            phase: Phase::Playing,
            trick: TrickPlay::new(vec![Vec::new(); players], 0, false),
            last_result: None,
        };
        start_round(&mut state, None, rng);
        Ok(state)
    }

    fn to_act(state: &State) -> Vec<Seat> {
        match &state.phase {
            Phase::Playing => vec![state.trick.turn],
            Phase::RoundOver { ready } => (0..ready.len() as Seat).filter(|&s| !ready[s as usize]).collect(),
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
            hand: viewer.map(|s| t.hands[s as usize].clone()).unwrap_or_default(),
            hand_counts: t.hands.iter().map(Vec::len).collect(),
            turn: t.turn,
            last: t.last.clone(),
            passes: t.passes,
            table: t.table.clone(),
            finished: t.finished.clone(),
            played: t.played.clone(),
            last_result: state.last_result.clone(),
        }
    }

    fn apply(state: &mut State, seat: Seat, action: &Action, rng: &mut Rng) -> Result<Vec<Event>, RuleError> {
        let n = state.scores.len();
        match (&mut state.phase, action) {
            (Phase::Playing, Action::Play { combo }) => {
                let rules = Rules { opts: &state.opts };
                let evs = state.trick.play(seat, combo, &rules)?;
                let mut events: Vec<Event> = evs.into_iter().map(|event| Event::Trick { event }).collect();
                if state.trick.finished.len() >= n - 1 {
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
                    let leader = state.last_result.as_ref().map(|r| r.ranking[0]);
                    Ok(vec![start_round(state, leader, rng)])
                } else {
                    Ok(vec![])
                }
            }
            _ => Err(illegal("action not allowed in this phase")),
        }
    }

    fn outcome(state: &State) -> Option<Outcome> {
        if state.phase != Phase::MatchOver {
            return None;
        }
        let mut ranking: Vec<Seat> = (0..state.scores.len() as Seat).collect();
        ranking.sort_by_key(|&s| std::cmp::Reverse(state.scores[s as usize]));
        Some(Outcome {
            scores: state.scores.clone(),
            ranking,
            summary: format!("{} 局结束", state.round),
        })
    }

    fn hands(state: &State) -> Vec<Vec<Card>> {
        state.trick.hands.clone()
    }

    fn bot(level: Level) -> Box<dyn Bot<Self>> {
        Box::new(HeuristicBot { level })
    }

    fn query(view: &View, query: &Value) -> Result<Value, RuleError> {
        let rules = Rules { opts: &view.opts };
        let ctx = QueryCtx {
            hand: &view.hand,
            last: view.last.as_ref().map(|(_, c)| c),
            played: &view.played,
            deck: build_deck(view.opts.decks as usize, true),
        };
        climbing_query(&rules, ctx, query)
    }

    fn llm_context(view: &View, seat: Seat) -> Option<LlmContext> {
        if view.phase != Phase::Playing || view.turn != seat {
            return None;
        }
        let rules = Rules { opts: &view.opts };
        let mut plays = rules.responses(&view.hand, view.last.as_ref().map(|(_, c)| c));
        pc_climbing::sort_for_hints(&rules, &mut plays);
        let mut options: Vec<LlmOption> = plays
            .into_iter()
            .take(60)
            .map(|c| LlmOption { label: describe(&c), action: json!(Action::Play { combo: c }) })
            .collect();
        if view.last.is_some() {
            options.insert(0, LlmOption { label: "不出 (pass)".into(), action: json!(Action::Pass) });
        }
        let counts: Vec<String> = view
            .hand_counts
            .iter()
            .enumerate()
            .map(|(s, c)| format!("座位{s}: {c}张{}", if s as Seat == seat { "(你)" } else { "" }))
            .collect();
        Some(LlmContext {
            rules: RULES_PRIMER.into(),
            situation: format!(
                "你是座位{seat}。你的手牌: {}\n各家剩余: {}\n桌面最大牌: {}\n已出完: {:?}\n本局已出的牌: {}",
                cards_str(&view.hand),
                counts.join(", "),
                view.last.as_ref().map(|(s, c)| format!("座位{s} 出 {}", describe(c))).unwrap_or("无（你领出）".into()),
                view.finished,
                cards_str(&view.played),
            ),
            options,
        })
    }
}

const RULES_PRIMER: &str = "争上游：每人各自为战，先出完手牌者为上游。牌序 3<4<…<K<A<2<小王<大王。\
牌型：单张、对子、三张、三带一/三带二、顺子(≥5张,不含2和王)、连对(≥3对)、飞机(连续三张,可带同数量单/对)、\
炸弹(四张同点,压一切非炸弹)、王炸(大小王,最大)。跟牌须同牌型同张数且更大，或用炸弹。";

fn cards_str(cards: &[Card]) -> String {
    cards.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" ")
}

pub fn describe(c: &Combo) -> String {
    format!("{:?}: {}", c.kind, cards_str(&c.cards))
}

/// The public part of the trick (hands are filled in by determinization).
fn public_trick(view: &View, partner_takes_lead: bool) -> TrickPlay {
    TrickPlay {
        hands: vec![Vec::new(); view.hand_counts.len()],
        turn: view.turn,
        last: view.last.clone(),
        passes: view.passes,
        finished: view.finished.clone(),
        table: view.table.clone(),
        played: view.played.clone(),
        partner_takes_lead,
    }
}

pub struct HeuristicBot {
    pub level: Level,
}

impl Bot<ZhengShangYou> for HeuristicBot {
    fn decide(&mut self, view: &View, seat: Seat, rng: &mut Rng) -> Action {
        if !matches!(view.phase, Phase::Playing) {
            return Action::Next;
        }
        let rules = Rules { opts: &view.opts };
        let sit = Situation {
            me: seat,
            hand: &view.hand,
            last: view.last.as_ref().map(|(s, c)| (*s, c)),
            hand_counts: &view.hand_counts,
            finished: &view.finished,
            teams: false,
            close: 3,
            follow_threshold: None,
        };
        let heuristic = heuristic_choose(&rules, &sit, self.level, rng);
        let searched = matches!(self.level, Level::Hard | Level::Master).then(|| {
            let knowledge = Knowledge {
                me: seat,
                deck: build_deck(view.opts.decks as usize, true),
                my_hand: &view.hand,
                played: &view.played,
                hand_counts: &view.hand_counts,
                known: vec![],
            };
            search_move(&rules, &public_trick(view, false), false, &knowledge, self.level, &heuristic, false, false, rng)
        });
        let choice = match searched.flatten() {
            Some(m) => m,
            None => heuristic,
        };
        match choice {
            Some(combo) => Action::Play { combo },
            None => Action::Pass,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::rng_from_seed;

    /// Bots play complete matches; cards are conserved and every bot move is legal.
    #[test]
    fn bots_play_full_matches() {
        for seed in 0..20u64 {
            let mut rng = rng_from_seed(seed);
            let players = 2 + (seed as usize % 5);
            let opts = Options { decks: if players > 4 { 2 } else { 1 }, ..Options::default() };
            let total = 54 * opts.decks as usize;
            let mut state = ZhengShangYou::setup(&opts, players, &mut rng).unwrap();
            let mut steps = 0;
            while ZhengShangYou::outcome(&state).is_none() {
                for seat in ZhengShangYou::to_act(&state) {
                    let view = ZhengShangYou::view(&state, Some(seat));
                    let level = [Level::Easy, Level::Normal, Level::Hard][seat as usize % 3];
                    let action = ZhengShangYou::bot(level).decide(&view, seat, &mut rng);
                    ZhengShangYou::apply(&mut state, seat, &action, &mut rng)
                        .unwrap_or_else(|e| panic!("seed {seed}: {action:?}: {e}"));
                }
                if state.phase == Phase::Playing {
                    let held: usize = state.trick.hands.iter().map(Vec::len).sum();
                    assert_eq!(held + state.trick.played.len(), total);
                }
                steps += 1;
                assert!(steps < 5000, "match did not terminate");
            }
            assert_eq!(ZhengShangYou::outcome(&state).unwrap().scores.iter().sum::<i64>(), 0);
        }
    }

    #[test]
    fn view_hides_other_hands() {
        let mut rng = rng_from_seed(1);
        let state = ZhengShangYou::setup(&Options::default(), 4, &mut rng).unwrap();
        let v = ZhengShangYou::view(&state, Some(2));
        assert_eq!(v.hand, state.trick.hands[2]);
        assert!(ZhengShangYou::view(&state, None).hand.is_empty());
    }
}
