//! 争上游: every player for themselves; first to shed all cards is 上游.
//! A match is several deals; each deal scores by finishing place.

pub mod rules;

use pc_climbing::{
    PassRecord,    Teams,
    search_move, Knowledge, QueryCtx,climbing_query, heuristic_choose, Combo, ComboRules, Situation, TableAct, TrickEvent, TrickPlay};
use pc_core::card::build_deck;
use pc_core::{
    illegal, random_index, shuffle, Bot, Card, Game, GameMeta, Level, LlmContext, LlmOption, Outcome, Rng, RuleError, Seat,
    Suit,
};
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
    /// Public record of passes this deal (what each pass declined).
    pub pass_log: Vec<PassRecord>,
    pub last_result: Option<RoundResult>,
}

pub struct ZhengShangYou;

fn deal(opts: &Options, n: usize, rng: &mut Rng) -> Vec<Vec<Card>> {
    let mut deck = build_deck(opts.decks as usize, true);
    shuffle(&mut deck, rng);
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
            random_index(rng, n) as Seat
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
        // A 1-unit "straight" would be hinted but never classify as one.
        if opts.min_straight < 2 || opts.min_pair_straight < 2 {
            return Err(RuleError::BadInput("straights need at least 2 units".into()));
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
            pass_log: t.pass_log.clone(),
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
                *ready.get_mut(seat as usize).ok_or(RuleError::NotYourTurn)? = true;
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
炸弹(四张同点,压一切非炸弹)、王炸(一副牌大小王,两副牌四王,最大)。跟牌须同牌型同张数且更大，或用炸弹。";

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
        pass_log: view.pass_log.clone(),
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
            teams: Teams::None,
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
                passes: &view.pass_log,
                teams: Teams::None,
            };
            search_move(&rules, &public_trick(view, false), Teams::None, &knowledge, self.level, &heuristic, false, false, rng)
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

#[cfg(test)]
mod more_tests {
    use super::*;
    use pc_core::{cards, rng_from_seed};

    fn setup(opts: &Options, players: usize, seed: u64) -> (State, Rng) {
        let mut rng = rng_from_seed(seed);
        let state = ZhengShangYou::setup(opts, players, &mut rng).unwrap();
        (state, rng)
    }

    /// A rigged deal: `hands[i]` for seat `i`, `leader` to play.
    fn rigged(opts: &Options, hands: &[&str], leader: Seat) -> State {
        let (mut state, _) = setup(opts, hands.len(), 0);
        state.trick = TrickPlay::new(hands.iter().map(|h| cards(h)).collect(), leader, false);
        state
    }

    fn play(state: &mut State, seat: Seat, s: &str) -> Result<Vec<Event>, RuleError> {
        let rules = Rules { opts: &state.opts };
        let combo = rules.classify(&cards(s)).into_iter().next().expect("valid combo");
        ZhengShangYou::apply(state, seat, &Action::Play { combo }, &mut rng_from_seed(0))
    }

    #[test]
    fn setup_rejects_bad_input() {
        let mut rng = rng_from_seed(0);
        let d = Options::default();
        for players in [0, 1, 7, 10] {
            assert!(matches!(ZhengShangYou::setup(&d, players, &mut rng), Err(RuleError::BadInput(_))));
        }
        for opts in [
            Options { decks: 0, ..d.clone() },
            Options { decks: 3, ..d.clone() },
            Options { rounds: 0, ..d.clone() },
            Options { min_straight: 1, ..d.clone() },
            Options { min_straight: 0, ..d.clone() },
            Options { min_pair_straight: 1, ..d.clone() },
        ] {
            assert!(matches!(ZhengShangYou::setup(&opts, 4, &mut rng), Err(RuleError::BadInput(_))), "{opts:?}");
        }
        let meta = ZhengShangYou::meta();
        assert_eq!(meta.id, "zhengshangyou");
        assert!(!meta.teams);
        for players in meta.min_players..=meta.max_players {
            assert!(ZhengShangYou::setup(&d, players as usize, &mut rng).is_ok());
        }
    }

    /// Bug regression: a 1-unit "straight" used to be hinted (and chosen by
    /// bots) but rejected by the rules, wedging the deal.
    #[test]
    fn short_straight_options_would_hint_unplayable_combos() {
        let o = Options { min_straight: 1, min_pair_straight: 1, ..Options::default() };
        let r = Rules { opts: &o };
        let hand = cards("3S 3H 9D");
        let bogus = r.enumerate(&hand).into_iter().find(|c| matches!(c.kind, pc_climbing::ComboKind::Straight)).unwrap();
        assert!(!r.classify(&bogus.cards).iter().any(|c| c.same_play(&bogus)));
    }

    #[test]
    fn heart_three_leads_first_deal() {
        let heart3 = Card::new(3, Suit::Hearts);
        for seed in 0..10 {
            let (state, _) = setup(&Options::default(), 4, seed);
            let holder = state.trick.hands.iter().position(|h| h.contains(&heart3)).unwrap();
            assert_eq!(state.trick.turn as usize, holder);
        }
        // Random leader otherwise: over many seeds more than one seat leads.
        let opts = Options { heart_three_leads: false, ..Options::default() };
        let leaders: std::collections::HashSet<Seat> = (0..20).map(|seed| setup(&opts, 4, seed).0.trick.turn).collect();
        assert!(leaders.len() > 1);
        // Two decks: one of the two ♥3 holders leads.
        let opts = Options { decks: 2, ..Options::default() };
        let (state, _) = setup(&opts, 6, 3);
        assert!(state.trick.hands[state.trick.turn as usize].contains(&heart3));
        assert_eq!(state.trick.hands.iter().map(Vec::len).sum::<usize>(), 108);
    }

    #[test]
    fn rule_errors() {
        let opts = Options::default();
        let mut state = rigged(&opts, &["3S 4S", "5S 6S", "7S 8S"], 0);
        let mut rng = rng_from_seed(0);
        // Wrong seat, passing on lead, wrong-phase action.
        assert_eq!(play(&mut state, 1, "5S").unwrap_err(), RuleError::NotYourTurn);
        assert!(matches!(ZhengShangYou::apply(&mut state, 0, &Action::Pass, &mut rng), Err(RuleError::Illegal(_))));
        assert!(matches!(ZhengShangYou::apply(&mut state, 0, &Action::Next, &mut rng), Err(RuleError::Illegal(_))));
        // Cards not held / misdeclared combo / not beating.
        assert!(matches!(play(&mut state, 0, "AS"), Err(RuleError::Illegal(_))));
        let fake = Combo::new(pc_climbing::ComboKind::Pair, 4, 1, cards("3S 4S"));
        assert!(ZhengShangYou::apply(&mut state, 0, &Action::Play { combo: fake }, &mut rng).is_err());
        let empty = Combo::new(pc_climbing::ComboKind::Single, 3, 1, vec![]);
        assert!(ZhengShangYou::apply(&mut state, 0, &Action::Play { combo: empty }, &mut rng).is_err());
        play(&mut state, 0, "4S").unwrap();
        assert!(matches!(play(&mut state, 1, "3S"), Err(RuleError::Illegal(_))), "not in hand");
        let mut low = rigged(&opts, &["4S 9S", "3S 6S", "7S 8S"], 0);
        play(&mut low, 0, "4S").unwrap();
        assert!(matches!(play(&mut low, 1, "3S"), Err(RuleError::Illegal(_))), "does not beat");
        assert_eq!(ZhengShangYou::to_act(&low), vec![1]);
    }

    #[test]
    fn round_and_match_flow() {
        let opts = Options { rounds: 2, ..Options::default() };
        let mut state = rigged(&opts, &["3S", "5S 6S", "7S 8S"], 0);
        let mut rng = rng_from_seed(4);
        let evs = play(&mut state, 0, "3S").unwrap();
        assert!(evs.iter().any(|e| matches!(e, Event::Trick { event: TrickEvent::Finished { seat: 0, place: 1 } })));
        assert_eq!(state.phase, Phase::Playing);
        // Seat 0 is out: seat 1 leads. Seat 2 finishes second and the round ends.
        assert_eq!(state.trick.turn, 1);
        play(&mut state, 1, "5S").unwrap();
        play(&mut state, 2, "7S").unwrap();
        ZhengShangYou::apply(&mut state, 1, &Action::Pass, &mut rng).unwrap();
        assert_eq!(state.trick.turn, 2, "seat 2 won the trick");
        let evs = play(&mut state, 2, "8S").unwrap();
        assert!(evs.iter().any(|e| matches!(e, Event::RoundOver { .. })));
        let result = state.last_result.clone().unwrap();
        assert_eq!(result.ranking, vec![0, 2, 1]);
        assert_eq!(result.deltas, vec![2, -2, 0]);
        assert_eq!(result.leftovers[1], cards("6S"));
        assert!(matches!(state.phase, Phase::RoundOver { .. }));
        assert!(ZhengShangYou::outcome(&state).is_none());
        assert_eq!(ZhengShangYou::to_act(&state), vec![0, 1, 2]);
        assert!(ZhengShangYou::llm_context(&ZhengShangYou::view(&state, Some(0)), 0).is_none());
        // Wrong-phase actions and out-of-range seats are rejected, not panics.
        assert!(play(&mut state, 0, "3S").is_err());
        assert!(ZhengShangYou::apply(&mut state, 0, &Action::Pass, &mut rng).is_err());
        assert_eq!(ZhengShangYou::apply(&mut state, 9, &Action::Next, &mut rng).unwrap_err(), RuleError::NotYourTurn);
        let v = ZhengShangYou::view(&state, Some(1));
        assert_eq!(ZhengShangYou::bot(Level::Normal).decide(&v, 1, &mut rng), Action::Next);
        for s in [0, 0, 1] {
            assert!(ZhengShangYou::apply(&mut state, s, &Action::Next, &mut rng).unwrap().is_empty());
        }
        assert_eq!(ZhengShangYou::to_act(&state), vec![2]);
        let evs = ZhengShangYou::apply(&mut state, 2, &Action::Next, &mut rng).unwrap();
        assert!(matches!(evs[..], [Event::Deal { round: 2, leader: 0 }]), "上游 leads the next deal");
        assert_eq!(state.trick.hands.iter().map(Vec::len).sum::<usize>(), 54);
        // Finish round 2 quickly: rig and play out.
        state.trick = TrickPlay::new(vec![cards("3S"), cards("4S"), cards("5S")], 2, false);
        play(&mut state, 2, "5S").unwrap();
        ZhengShangYou::apply(&mut state, 0, &Action::Pass, &mut rng).unwrap();
        ZhengShangYou::apply(&mut state, 1, &Action::Pass, &mut rng).unwrap();
        let evs = play(&mut state, 0, "3S").unwrap();
        assert!(evs.iter().any(|e| matches!(e, Event::MatchOver { .. })));
        assert_eq!(state.phase, Phase::MatchOver);
        assert!(ZhengShangYou::to_act(&state).is_empty());
        let out = ZhengShangYou::outcome(&state).unwrap();
        assert_eq!(out.scores, vec![2, -4, 2]);
        assert_eq!(out.ranking, vec![0, 2, 1]);
        assert!(out.summary.contains('2'));
        assert!(ZhengShangYou::apply(&mut state, 0, &Action::Next, &mut rng).is_err());
        assert_eq!(ZhengShangYou::hands(&state), state.trick.hands);
    }

    #[test]
    fn llm_context_lists_legal_options() {
        let opts = Options::default();
        let mut state = rigged(&opts, &["3S 4S 4H", "5S 6S", "7S 8S"], 0);
        let ctx = ZhengShangYou::llm_context(&ZhengShangYou::view(&state, Some(0)), 0).unwrap();
        assert!(ctx.rules.contains("争上游"));
        assert!(ctx.situation.contains("无（你领出）"));
        assert!(ctx.options.iter().all(|o| !o.label.contains("pass")), "no pass on lead");
        assert!(ZhengShangYou::llm_context(&ZhengShangYou::view(&state, Some(1)), 1).is_none(), "not your turn");
        play(&mut state, 0, "3S").unwrap();
        let ctx = ZhengShangYou::llm_context(&ZhengShangYou::view(&state, Some(1)), 1).unwrap();
        assert!(ctx.options[0].label.contains("pass"));
        assert!(ctx.situation.contains("座位0 出"));
        for o in &ctx.options {
            let a: Action = serde_json::from_value(o.action.clone()).unwrap();
            let mut s = state.clone();
            ZhengShangYou::apply(&mut s, 1, &a, &mut rng_from_seed(0)).unwrap();
        }
        assert_eq!(describe(&state.trick.last.clone().unwrap().1), "Single: 3S");
    }

    #[test]
    fn hard_bots_search_and_play_legally() {
        let opts = Options::default();
        let state = rigged(&opts, &["3S 3H 9D KC", "5S 6S 7H", "8S 8D"], 0);
        let mut rng = rng_from_seed(2);
        for level in [Level::Hard, Level::Master] {
            let v = ZhengShangYou::view(&state, Some(0));
            let a = ZhengShangYou::bot(level).decide(&v, 0, &mut rng);
            ZhengShangYou::apply(&mut state.clone(), 0, &a, &mut rng).unwrap();
        }
    }

    #[test]
    fn query_variants() {
        let opts = Options::default();
        let state = rigged(&opts, &["3S 3H 4S 2D LJ", "5S 6S", "7S 8S"], 0);
        let v = ZhengShangYou::view(&state, Some(0));
        let hints: Vec<Combo> = serde_json::from_value(ZhengShangYou::query(&v, &json!({"type": "hints"})).unwrap()).unwrap();
        assert!(!hints.is_empty());
        assert!(!hints[0].is_bomb());
        let arranged: Vec<Card> =
            serde_json::from_value(ZhengShangYou::query(&v, &json!({"type": "arrange"})).unwrap()).unwrap();
        assert_eq!(arranged, cards("LJ 2D 4S 3S 3H"));
        let counter = ZhengShangYou::query(&v, &json!({"type": "counter"})).unwrap();
        let rows = counter.as_array().unwrap();
        assert_eq!(rows.len(), 15, "one row per rank incl. jokers");
        assert_eq!(rows[0], json!({"rank": 17, "left": 1}));
        assert_eq!(rows[1], json!({"rank": 16, "left": 0}));
        let left: u64 = rows.iter().map(|r| r["left"].as_u64().unwrap()).sum();
        assert_eq!(left, 54 - 5);
        let m = ZhengShangYou::query(&v, &json!({"type": "match", "cards": ["3S", "3H"]})).unwrap();
        assert_eq!(m.as_array().unwrap().len(), 1);
        let m = ZhengShangYou::query(&v, &json!({"type": "match", "cards": ["AS"]})).unwrap();
        assert_eq!(m, json!([]), "cards not held");
        for bad in [json!({"type": "nope"}), json!(null), json!({"type": "match"}), json!({"type": "match", "cards": ["ZZ"]})] {
            assert!(matches!(ZhengShangYou::query(&v, &bad), Err(RuleError::BadInput(_))), "{bad}");
        }
    }

    #[test]
    fn option_variants_classify() {
        use pc_climbing::ComboKind::*;
        let kinds = |o: &Options, s: &str| -> Vec<pc_climbing::ComboKind> {
            Rules { opts: o }.classify(&cards(s)).iter().map(|c| c.kind).collect()
        };
        let none = Options { kicker: Kicker::None, ..Options::default() };
        assert!(kinds(&none, "9S 9H 9D 4C").is_empty());
        assert!(kinds(&none, "9S 9H 9D 4C 4D").is_empty());
        assert!(kinds(&none, "5S 5H 5D 6S 6H 6D 3C 9C").is_empty());
        assert_eq!(kinds(&none, "5S 5H 5D 6S 6H 6D"), vec![TripleStraight]);
        let single = Options { kicker: Kicker::Single, ..Options::default() };
        assert_eq!(kinds(&single, "9S 9H 9D 4C"), vec![TripleWithOne]);
        assert!(kinds(&single, "9S 9H 9D 4C 4D").is_empty());
        assert_eq!(kinds(&single, "5S 5H 5D 6S 6H 6D 3C 9C"), vec![PlaneWithSingles]);
        let pair = Options { kicker: Kicker::Pair, ..Options::default() };
        assert!(kinds(&pair, "9S 9H 9D 4C").is_empty());
        assert_eq!(kinds(&pair, "9S 9H 9D 4C 4D"), vec![TripleWithPair]);
        assert!(kinds(&pair, "5S 5H 5D 6S 6H 6D 3C 9C 9D 3D").contains(&PlaneWithPairs));
        assert!(kinds(&pair, "5S 5H 5D 6S 6H 6D 3C 9C 9D 8D").is_empty(), "kickers must pair up");
        // A run of four triples read as a 3-unit plane carrying the fourth triple.
        let long = kinds(&Options::default(), "5S 5H 5D 6S 6H 6D 7S 7H 7D 8S 8H 8D");
        assert_eq!(long.iter().filter(|k| **k == PlaneWithSingles).count(), 2);
        assert!(long.contains(&TripleStraight));
        let two = Options { two_in_straight: true, ..Options::default() };
        assert_eq!(kinds(&two, "JS QS KH AD 2C"), vec![Straight]);
        assert_eq!(kinds(&two, "KS KH AS AD 2C 2D"), vec![PairStraight]);
        let short = Options { min_straight: 3, min_pair_straight: 2, ..Options::default() };
        assert_eq!(kinds(&short, "3S 4H 5D"), vec![Straight]);
        assert_eq!(kinds(&short, "3S 3H 4S 4D"), vec![PairStraight]);
        assert!(kinds(&Options::default(), "3S 4H 5D").is_empty());
        // Two decks: the joker bomb needs all four jokers; bombs grow to 8 cards.
        let d2 = Options { decks: 2, ..Options::default() };
        assert!(kinds(&d2, "LJ BJ").is_empty());
        assert_eq!(kinds(&d2, "LJ LJ"), vec![Pair]);
        assert_eq!(kinds(&d2, "LJ LJ BJ BJ"), vec![JokerBomb]);
        assert!(kinds(&d2, "LJ LJ LJ").is_empty(), "no joker triple");
        assert_eq!(kinds(&d2, "9S 9H 9D 9C 9S 9H"), vec![Bomb]);
        assert_eq!(kinds(&d2, "9S 9H 9D LJ LJ"), vec![TripleWithPair]);
        assert!(kinds(&d2, "").is_empty());
        let r = Rules { opts: &d2 };
        let c = |s: &str| r.classify(&cards(s)).remove(0);
        assert!(r.beats(&c("3S 3H 3D 3C 3S"), &c("AS AH AD AC")), "bigger bomb wins");
        assert!(!r.beats(&c("AS AH AD AC"), &c("3S 3H 3D 3C 3S")));
        assert!(!r.beats(&c("9S"), &c("3S 3H 3D 3C")));
        assert!(!r.beats(&c("3S 3H 3D 3C 3S"), &c("LJ LJ BJ BJ")));
        assert!(r.enumerate(&cards("LJ LJ BJ BJ")).iter().any(|c| c.kind == JokerBomb));
        assert_eq!(r.strength(&c("LJ LJ BJ BJ")), 1.0);
        assert_eq!(r.order(Card::new(2, Suit::Clubs)), 15);
        // Enumerating with Kicker::None / Single / Pair skips the disallowed kinds.
        let hand = cards("5S 5H 5D 6S 6H 6D 3C 3D 9C 9D");
        for (o, bad) in [(&none, vec![TripleWithOne, TripleWithPair, PlaneWithSingles, PlaneWithPairs]), (&single, vec![TripleWithPair, PlaneWithPairs]), (&pair, vec![TripleWithOne, PlaneWithSingles])] {
            let all = Rules { opts: o }.enumerate(&hand);
            assert!(all.iter().all(|c| !bad.contains(&c.kind)), "{:?}", o.kicker);
        }
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;
    use pc_core::rng_from_seed;
    use rand::Rng as _;

    fn hints(view: &View) -> Vec<Combo> {
        serde_json::from_value(ZhengShangYou::query(view, &json!({"type": "hints"})).unwrap()).unwrap()
    }

    /// A uniformly random legal action from the client's point of view.
    fn random_action(view: &View, rng: &mut Rng) -> Action {
        if view.phase != Phase::Playing {
            return Action::Next;
        }
        let mut options: Vec<Action> = hints(view).into_iter().map(|combo| Action::Play { combo }).collect();
        if view.last.is_some() {
            options.push(Action::Pass);
            // Passing is the common choice in real play; weight it up.
            options.push(Action::Pass);
        }
        assert!(!options.is_empty(), "no legal action when leading");
        options[random_index(rng, options.len())].clone()
    }

    fn options_for(seed: u64) -> (Options, usize) {
        let players = 2 + (seed as usize % 5);
        let opts = Options {
            decks: if players >= 5 || seed.is_multiple_of(7) { 2 } else { 1 },
            rounds: 1 + (seed % 3) as u8,
            min_straight: 3 + (seed % 3) as u8,
            min_pair_straight: 2 + (seed % 2) as u8,
            kicker: [Kicker::Any, Kicker::None, Kicker::Single, Kicker::Pair][(seed / 5) as usize % 4],
            two_in_straight: seed % 4 == 1,
            heart_three_leads: seed % 3 != 2,
        };
        (opts, players)
    }

    fn check_view(state: &State, seat: Seat) -> View {
        let v = ZhengShangYou::view(state, Some(seat));
        assert_eq!(v.me, Some(seat));
        assert_eq!(v.hand, state.trick.hands[seat as usize]);
        assert_eq!(v.hand_counts, state.trick.hands.iter().map(Vec::len).collect::<Vec<_>>());
        // The serialized view never carries another live hand.
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json.as_object().unwrap().keys().filter(|k| k.contains("hand")).count(), 2);
        v
    }

    /// Exercise every client helper and bot on `view`; their actions must be legal.
    fn probe(state: &State, view: &View, seat: Seat, step: usize, rng: &mut Rng) {
        let acting = ZhengShangYou::to_act(state).contains(&seat);
        for q in [json!({"type": "arrange"}), json!({"type": "counter"})] {
            ZhengShangYou::query(view, &q).unwrap();
        }
        let arranged: Vec<Card> = serde_json::from_value(ZhengShangYou::query(view, &json!({"type": "arrange"})).unwrap()).unwrap();
        let mut a = arranged.clone();
        a.sort();
        assert_eq!(a, view.hand, "arrange is a permutation of the hand");
        let counter = ZhengShangYou::query(view, &json!({"type": "counter"})).unwrap();
        let left: usize = counter.as_array().unwrap().iter().map(|r| r["left"].as_u64().unwrap() as usize).sum();
        assert_eq!(left, 54 * view.opts.decks as usize - view.hand.len() - view.played.len());
        assert!(ZhengShangYou::query(view, &json!({"type": "bogus"})).is_err());
        for h in hints(view).iter().take(4) {
            let m: Vec<Combo> =
                serde_json::from_value(ZhengShangYou::query(view, &json!({"type": "match", "cards": h.cards})).unwrap()).unwrap();
            assert!(m.iter().any(|c| c.same_play(h)), "match finds hinted {h:?}");
        }
        if let Some(ctx) = ZhengShangYou::llm_context(view, seat) {
            assert!(acting && !ctx.options.is_empty());
            let pick = &ctx.options[random_index(rng, ctx.options.len())];
            let a: Action = serde_json::from_value(pick.action.clone()).unwrap();
            ZhengShangYou::apply(&mut state.clone(), seat, &a, rng).unwrap_or_else(|e| panic!("llm option {a:?}: {e}"));
        }
        let mut levels = vec![Level::Easy, Level::Normal];
        if step.is_multiple_of(40) {
            levels.push(Level::Hard);
        }
        if step.is_multiple_of(400) {
            levels.push(Level::Master);
        }
        for level in levels {
            let a = ZhengShangYou::bot(level).decide(view, seat, rng);
            if acting {
                ZhengShangYou::apply(&mut state.clone(), seat, &a, rng).unwrap_or_else(|e| panic!("{level:?} bot {a:?}: {e}"));
            }
        }
    }

    #[test]
    fn random_play_is_always_accepted() {
        for seed in 0..60u64 {
            let (opts, players) = options_for(seed);
            let total = 54 * opts.decks as usize;
            let mut rng = rng_from_seed(seed);
            let mut state = ZhengShangYou::setup(&opts, players, &mut rng).unwrap();
            let mut steps = 0;
            while ZhengShangYou::outcome(&state).is_none() {
                let actors = ZhengShangYou::to_act(&state);
                assert!(!actors.is_empty(), "seed {seed}: nobody to act");
                for seat in actors {
                    let view = check_view(&state, seat);
                    if steps % 7 == 0 {
                        probe(&state, &view, seat, steps, &mut rng);
                        let other = (seat + 1) % players as Seat;
                        probe(&state, &ZhengShangYou::view(&state, Some(other)), other, steps + 1, &mut rng);
                        let spectator = ZhengShangYou::view(&state, None);
                        assert!(spectator.hand.is_empty());
                        ZhengShangYou::query(&spectator, &json!({"type": "counter"})).unwrap();
                    }
                    // Someone else acting is always rejected without changing the state.
                    let other = (seat + 1) % players as Seat;
                    if state.phase == Phase::Playing {
                        let before = serde_json::to_value(&state).unwrap();
                        assert!(ZhengShangYou::apply(&mut state, other, &Action::Pass, &mut rng).is_err());
                        assert!(ZhengShangYou::apply(&mut state, seat, &Action::Next, &mut rng).is_err());
                        assert_eq!(serde_json::to_value(&state).unwrap(), before);
                    }
                    let action = random_action(&view, &mut rng);
                    ZhengShangYou::apply(&mut state, seat, &action, &mut rng)
                        .unwrap_or_else(|e| panic!("seed {seed}: legal {action:?} rejected: {e}"));
                }
                if state.phase == Phase::Playing {
                    let held: usize = state.trick.hands.iter().map(Vec::len).sum();
                    assert_eq!(held + state.trick.played.len(), total, "seed {seed}: cards conserved");
                }
                assert!(ZhengShangYou::view(&state, None).hand.is_empty());
                steps += 1;
                assert!(steps < 20_000, "seed {seed}: match did not terminate");
            }
            let out = ZhengShangYou::outcome(&state).unwrap();
            assert_eq!(out.scores.iter().sum::<i64>(), 0);
            assert_eq!(out.ranking.len(), players);
            // The snapshot round-trips.
            let snap: State = serde_json::from_value(serde_json::to_value(&state).unwrap()).unwrap();
            assert_eq!(snap.scores, state.scores);
        }
    }
}
