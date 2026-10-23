//! 掼蛋: four players in fixed partnerships (seats 0/2 vs 1/3), two decks.
//!
//! Each deal is played at the level of the team that won the previous deal.
//! Finishing places decide the upgrade (双上 +3, 1·3 名 +2, 1·4 名 +1); the
//! match is won by a team that wins a deal while playing its own A with its
//! partner not last. Between deals the losers pay tribute (进贡/还贡, 抗贡).

pub mod rules;

use pc_climbing::{
    PassRecord,    Teams,
    search_move, Knowledge, QueryCtx,
    climbing_query, heuristic_choose, sort_for_hints, Combo, ComboRules, Planner, Situation, TableAct, TrickEvent,
    TrickPlay,
};
use pc_core::card::{build_deck, ACE, BIG_JOKER};
use pc_core::{
    illegal, remove_cards, Bot, Card, Game, GameMeta, Level, LlmContext, LlmOption, Outcome, Rng, RuleError, Seat,
};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ts_rs::TS;

pub use rules::{return_candidates, tribute_candidates, Rules};

pub const PLAYERS: usize = 4;

pub fn team(s: Seat) -> usize {
    s as usize % 2
}

pub fn partner(s: Seat) -> Seat {
    (s + 2) % 4
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "GuandanOptions")]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub start_level: u8,
    /// Failed attempts at A before the team drops back to 2 (0 = never).
    pub a_fail_limit: u8,
    pub tribute: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { start_level: 2, a_fail_limit: 3, tribute: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "GuandanAction")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    Play { combo: Combo },
    Pass,
    Tribute { card: Card },
    Return { card: Card },
    Next,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "GuandanTribute")]
#[serde(rename_all = "camelCase")]
pub struct TributeLink {
    pub giver: Seat,
    /// Assigned once every giver has chosen (双下 pairs the larger tribute with 上游).
    pub receiver: Option<Seat>,
    pub card: Option<Card>,
    pub returned: Option<Card>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "GuandanPhase")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Phase {
    Tribute,
    Return,
    Playing,
    DealOver { ready: Vec<bool> },
    MatchOver { winner: u8 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "GuandanDealResult")]
#[serde(rename_all = "camelCase")]
pub struct DealResult {
    pub ranking: Vec<Seat>,
    pub winner_team: u8,
    pub upgrade: u8,
    pub levels_before: [u8; 2],
    pub levels_after: [u8; 2],
    pub leftovers: Vec<Vec<Card>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export, rename = "GuandanEvent")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    Deal { deal: u32, level: u8, banker: u8 },
    AntiTribute { seats: Vec<Seat> },
    Tributes { links: Vec<TributeLink> },
    Returns { links: Vec<TributeLink> },
    Trick { event: TrickEvent },
    DealOver { result: DealResult },
    MatchOver { winner: u8 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub opts: Options,
    pub levels: [u8; 2],
    pub a_fails: [u8; 2],
    /// Team whose level is being played.
    pub banker: u8,
    pub deal: u32,
    pub phase: Phase,
    pub trick: TrickPlay,
    pub tribute: Vec<TributeLink>,
    /// Who leads once tribute is settled.
    pub pending_leader: Seat,
    pub last_result: Option<DealResult>,
}

impl State {
    pub fn level(&self) -> u8 {
        self.levels[self.banker as usize]
    }

    pub fn rules(&self) -> Rules {
        Rules { level: self.level() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export, rename = "GuandanView")]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub me: Option<Seat>,
    pub opts: Options,
    pub levels: [u8; 2],
    pub a_fails: [u8; 2],
    pub banker: u8,
    pub level: u8,
    pub deal: u32,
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
    pub tribute: Vec<TributeLink>,
    pub last_result: Option<DealResult>,
    /// Cards this player may give / return in the tribute phases.
    pub tribute_options: Vec<Card>,
}

impl View {
    pub fn rules(&self) -> Rules {
        Rules { level: self.level }
    }
}

pub struct GuanDan;

fn deal_hands(state: &mut State, rng: &mut Rng) {
    let mut deck = build_deck(2, true);
    deck.shuffle(rng);
    let hands: Vec<Vec<Card>> = deck.chunks(27).map(<[Card]>::to_vec).collect();
    state.trick = TrickPlay::new(hands, 0, true);
}

/// Start the next deal after `prev` (or the first deal when `None`).
fn start_deal(state: &mut State, rng: &mut Rng) -> Vec<Event> {
    state.deal += 1;
    deal_hands(state, rng);
    state.tribute.clear();
    let mut events = vec![Event::Deal { deal: state.deal, level: state.level(), banker: state.banker }];
    let Some(prev) = state.last_result.clone().filter(|_| state.opts.tribute) else {
        let leader = match &state.last_result {
            Some(r) => r.ranking[0],
            None => rand::Rng::gen_range(rng, 0..PLAYERS) as Seat,
        };
        begin_play(state, leader);
        return events;
    };
    let r = &prev.ranking;
    let double_down = team(r[0]) == team(r[1]);
    let givers: Vec<Seat> = if double_down { vec![r[2], r[3]] } else { vec![r[3]] };
    let big_jokers: usize = givers
        .iter()
        .map(|&g| state.trick.hands[g as usize].iter().filter(|c| c.rank == BIG_JOKER).count())
        .sum();
    if big_jokers >= 2 {
        events.push(Event::AntiTribute { seats: givers });
        begin_play(state, r[0]);
        return events;
    }
    state.tribute = givers
        .iter()
        .map(|&g| TributeLink { giver: g, receiver: None, card: None, returned: None })
        .collect();
    state.phase = Phase::Tribute;
    events
}

fn begin_play(state: &mut State, leader: Seat) {
    state.trick.turn = leader;
    state.trick.last = None;
    state.phase = Phase::Playing;
}

/// All givers have chosen: assign receivers, move the cards, pick the leader.
fn settle_tribute(state: &mut State) -> Event {
    let ranking = state.last_result.as_ref().expect("tribute follows a deal").ranking.clone();
    let rules = state.rules();
    if state.tribute.len() == 2 {
        let o = |l: &TributeLink| rules.order(l.card.unwrap());
        let (a, b) = (&state.tribute[0], &state.tribute[1]);
        // Larger tribute goes to 上游; ties go by seat order after 上游.
        let first_bigger = match o(a).cmp(&o(b)) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => a.giver == (ranking[0] + 1) % 4,
        };
        let (big, small) = if first_bigger { (0, 1) } else { (1, 0) };
        state.tribute[big].receiver = Some(ranking[0]);
        state.tribute[small].receiver = Some(ranking[1]);
        state.pending_leader = state.tribute[big].giver;
    } else {
        state.tribute[0].receiver = Some(ranking[0]);
        state.pending_leader = state.tribute[0].giver;
    }
    for link in &state.tribute {
        let card = link.card.unwrap();
        remove_cards(&mut state.trick.hands[link.giver as usize], &[card]);
        let to = &mut state.trick.hands[link.receiver.unwrap() as usize];
        to.push(card);
        to.sort();
    }
    state.phase = Phase::Return;
    Event::Tributes { links: state.tribute.clone() }
}

fn settle_returns(state: &mut State) -> Event {
    for link in &state.tribute {
        let card = link.returned.unwrap();
        remove_cards(&mut state.trick.hands[link.receiver.unwrap() as usize], &[card]);
        let to = &mut state.trick.hands[link.giver as usize];
        to.push(card);
        to.sort();
    }
    let leader = state.pending_leader;
    begin_play(state, leader);
    // Events go to everyone: the returned cards stay private (face down).
    let links = state.tribute.iter().map(|l| TributeLink { returned: None, ..l.clone() }).collect();
    Event::Returns { links }
}

fn deal_finished(state: &State) -> bool {
    let f = &state.trick.finished;
    (0..2).any(|t| f.iter().filter(|&&s| team(s) == t).count() == 2)
}

fn finish_deal(state: &mut State) -> Vec<Event> {
    let mut ranking = state.trick.finished.clone();
    let rest: Vec<Seat> = (0..PLAYERS as Seat).filter(|s| !ranking.contains(s)).collect();
    ranking.extend(rest);
    let winner = team(ranking[0]);
    let partner_place = ranking.iter().position(|&s| s == partner(ranking[0])).unwrap();
    let upgrade = [0, 3, 2, 1][partner_place];
    let before = state.levels;
    let playing_own_a = state.banker as usize == winner && state.level() == ACE;
    let mut match_won = false;

    // A failed attempt at A: the banker team was on A and did not win cleanly.
    let banker = state.banker as usize;
    if state.level() == ACE && (winner != banker || upgrade < 2) {
        state.a_fails[banker] += 1;
        if state.opts.a_fail_limit > 0 && state.a_fails[banker] >= state.opts.a_fail_limit {
            state.levels[banker] = 2;
            state.a_fails[banker] = 0;
        }
    }
    if playing_own_a && upgrade >= 2 {
        match_won = true;
    } else {
        state.levels[winner] = (state.levels[winner] + upgrade).min(ACE);
    }
    state.banker = winner as u8;
    let result = DealResult {
        ranking,
        winner_team: winner as u8,
        upgrade,
        levels_before: before,
        levels_after: state.levels,
        leftovers: state.trick.hands.clone(),
    };
    state.last_result = Some(result.clone());
    let mut events = vec![Event::DealOver { result }];
    if match_won {
        state.phase = Phase::MatchOver { winner: winner as u8 };
        events.push(Event::MatchOver { winner: winner as u8 });
    } else {
        state.phase = Phase::DealOver { ready: vec![false; PLAYERS] };
    }
    events
}

impl Game for GuanDan {
    type Options = Options;
    type State = State;
    type View = View;
    type Action = Action;
    type Event = Event;

    fn meta() -> GameMeta {
        GameMeta {
            id: "guandan".into(),
            name_zh: "掼蛋".into(),
            name_en: "Guan Dan".into(),
            min_players: 4,
            max_players: 4,
            default_players: 4,
            teams: true,
        }
    }

    fn setup(opts: &Options, players: usize, rng: &mut Rng) -> Result<State, RuleError> {
        if players != PLAYERS {
            return Err(RuleError::BadInput("掼蛋 needs exactly 4 players".into()));
        }
        if !(2..=ACE).contains(&opts.start_level) {
            return Err(RuleError::BadInput("start level must be 2..=A".into()));
        }
        let mut state = State {
            opts: opts.clone(),
            levels: [opts.start_level; 2],
            a_fails: [0; 2],
            banker: 0,
            deal: 0,
            phase: Phase::Playing,
            trick: TrickPlay::new(vec![Vec::new(); PLAYERS], 0, true),
            tribute: Vec::new(),
            pending_leader: 0,
            last_result: None,
        };
        start_deal(&mut state, rng);
        Ok(state)
    }

    fn to_act(state: &State) -> Vec<Seat> {
        match &state.phase {
            Phase::Playing => vec![state.trick.turn],
            Phase::Tribute => state.tribute.iter().filter(|l| l.card.is_none()).map(|l| l.giver).collect(),
            Phase::Return => state
                .tribute
                .iter()
                .filter(|l| l.returned.is_none())
                .filter_map(|l| l.receiver)
                .collect(),
            Phase::DealOver { ready } => (0..PLAYERS as Seat).filter(|&s| !ready[s as usize]).collect(),
            Phase::MatchOver { .. } => vec![],
        }
    }

    fn view(state: &State, viewer: Option<Seat>) -> View {
        let t = &state.trick;
        let hand = viewer.map(|s| t.hands[s as usize].clone()).unwrap_or_default();
        let rules = state.rules();
        let tribute_options = match (&state.phase, viewer) {
            (Phase::Tribute, Some(s)) if state.tribute.iter().any(|l| l.giver == s && l.card.is_none()) => {
                tribute_candidates(&rules, &hand)
            }
            (Phase::Return, Some(s)) if state.tribute.iter().any(|l| l.receiver == Some(s) && l.returned.is_none()) => {
                return_candidates(&rules, &hand)
            }
            _ => Vec::new(),
        };
        // Tribute cards are public once settled; while choosing, hide others' picks.
        let tribute = state
            .tribute
            .iter()
            .map(|l| {
                let mut l = l.clone();
                if state.phase == Phase::Tribute && Some(l.giver) != viewer {
                    l.card = None;
                }
                // 还贡 is face down: only the two players exchanging see the card.
                if l.receiver != viewer && Some(l.giver) != viewer {
                    l.returned = None;
                }
                l
            })
            .collect();
        View {
            me: viewer,
            opts: state.opts.clone(),
            levels: state.levels,
            a_fails: state.a_fails,
            banker: state.banker,
            level: state.level(),
            deal: state.deal,
            phase: state.phase.clone(),
            hand,
            hand_counts: t.hands.iter().map(Vec::len).collect(),
            turn: t.turn,
            last: t.last.clone(),
            passes: t.passes,
            table: t.table.clone(),
            finished: t.finished.clone(),
            played: t.played.clone(),
            pass_log: t.pass_log.clone(),
            tribute,
            last_result: state.last_result.clone(),
            tribute_options,
        }
    }

    fn apply(state: &mut State, seat: Seat, action: &Action, rng: &mut Rng) -> Result<Vec<Event>, RuleError> {
        match (&mut state.phase, action) {
            (Phase::Playing, Action::Play { combo }) => {
                let rules = state.rules();
                let evs = state.trick.play(seat, combo, &rules)?;
                let mut events: Vec<Event> = evs.into_iter().map(|event| Event::Trick { event }).collect();
                if deal_finished(state) {
                    events.extend(finish_deal(state));
                }
                Ok(events)
            }
            (Phase::Playing, Action::Pass) => {
                let evs = state.trick.pass(seat)?;
                Ok(evs.into_iter().map(|event| Event::Trick { event }).collect())
            }
            (Phase::Tribute, Action::Tribute { card }) => {
                let rules = state.rules();
                let link = state
                    .tribute
                    .iter_mut()
                    .find(|l| l.giver == seat && l.card.is_none())
                    .ok_or(RuleError::NotYourTurn)?;
                let hand = &state.trick.hands[seat as usize];
                if !tribute_candidates(&rules, hand).contains(card) {
                    return Err(illegal("tribute must be your highest card (wilds excepted)"));
                }
                link.card = Some(*card);
                if state.tribute.iter().all(|l| l.card.is_some()) {
                    return Ok(vec![settle_tribute(state)]);
                }
                Ok(vec![])
            }
            (Phase::Return, Action::Return { card }) => {
                let rules = state.rules();
                let link = state
                    .tribute
                    .iter_mut()
                    .find(|l| l.receiver == Some(seat) && l.returned.is_none())
                    .ok_or(RuleError::NotYourTurn)?;
                let hand = &state.trick.hands[seat as usize];
                if !return_candidates(&rules, hand).contains(card) {
                    return Err(illegal("return a card of rank 10 or lower (or your smallest card)"));
                }
                link.returned = Some(*card);
                if state.tribute.iter().all(|l| l.returned.is_some()) {
                    return Ok(vec![settle_returns(state)]);
                }
                Ok(vec![])
            }
            (Phase::DealOver { ready }, Action::Next) => {
                *ready.get_mut(seat as usize).ok_or(RuleError::NotYourTurn)? = true;
                if ready.iter().all(|&r| r) {
                    return Ok(start_deal(state, rng));
                }
                Ok(vec![])
            }
            _ => Err(illegal("action not allowed in this phase")),
        }
    }

    fn outcome(state: &State) -> Option<Outcome> {
        let Phase::MatchOver { winner } = state.phase else { return None };
        let scores = (0..PLAYERS as Seat).map(|s| if team(s) == winner as usize { 1 } else { -1 }).collect();
        let w = winner as Seat;
        Some(Outcome {
            scores,
            ranking: vec![w, w + 2, 1 - w, 3 - w],
            summary: format!("第{}局 {}队 过A获胜", state.deal, if winner == 0 { "南北" } else { "东西" }),
        })
    }

    fn hands(state: &State) -> Vec<Vec<Card>> {
        state.trick.hands.clone()
    }

    fn bot(level: Level) -> Box<dyn Bot<Self>> {
        Box::new(HeuristicBot { level })
    }

    fn query(view: &View, query: &Value) -> Result<Value, RuleError> {
        let ctx = QueryCtx {
            hand: &view.hand,
            last: view.last.as_ref().map(|(_, c)| c),
            played: &view.played,
            deck: build_deck(2, true),
        };
        climbing_query(&view.rules(), ctx, query)
    }

    fn llm_context(view: &View, seat: Seat) -> Option<LlmContext> {
        let rules = view.rules();
        let options: Vec<LlmOption> = match view.phase {
            Phase::Tribute => view
                .tribute_options
                .iter()
                .map(|&card| LlmOption { label: format!("进贡 {card}"), action: json!(Action::Tribute { card }) })
                .collect(),
            Phase::Return => view
                .tribute_options
                .iter()
                .map(|&card| LlmOption { label: format!("还贡 {card}"), action: json!(Action::Return { card }) })
                .collect(),
            Phase::Playing if view.turn == seat => {
                let mut plays = rules.responses(&view.hand, view.last.as_ref().map(|(_, c)| c));
                sort_for_hints(&rules, &mut plays);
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
        // Nothing to decide (e.g. a seat that is not giving / receiving tribute).
        if options.is_empty() {
            return None;
        }
        let counts: Vec<String> = view
            .hand_counts
            .iter()
            .enumerate()
            .map(|(s, c)| {
                let who = if s as Seat == seat { "你" } else if s as Seat == partner(seat) { "队友" } else { "对手" };
                format!("座位{s}({who}): {c}张")
            })
            .collect();
        Some(LlmContext {
            rules: RULES_PRIMER.into(),
            situation: format!(
                "当前级牌: {}（红桃{}为逢人配）。两队级数: 我方 {} / 对方 {}。\n你的手牌: {}\n各家剩余: {}\n桌面最大牌: {}\n已出完: {:?}",
                pc_core::Card::rank_char(view.level),
                pc_core::Card::rank_char(view.level),
                pc_core::Card::rank_char(view.levels[team(seat)]),
                pc_core::Card::rank_char(view.levels[1 - team(seat)]),
                view.hand.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" "),
                counts.join(", "),
                view.last
                    .as_ref()
                    .map(|(s, c)| format!("座位{s} 出 {}", describe(c)))
                    .unwrap_or("无（你领出）".into()),
                view.finished,
            ),
            options,
        })
    }
}

const RULES_PRIMER: &str = "掼蛋：四人两两对家组队，两副牌。牌序 2<3<…<A<级牌<小王<大王；红桃级牌为逢人配，可当任意非王牌。\
牌型：单张、对子、三张、三带二、顺子(恰5张)、木板(三连对)、钢板(二连三)、炸弹(4–10张同点)、同花顺、四王。\
炸弹大小：4张<5张<同花顺<6张<…<四王。跟牌须同牌型更大或用炸弹。队友领先时通常不必压牌，先出完的一方队伍获胜升级。";

pub fn describe(c: &Combo) -> String {
    format!("{:?}: {}", c.kind, c.cards.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" "))
}

/// The public part of the trick (hands are filled in by determinization).
fn public_trick(view: &View) -> TrickPlay {
    TrickPlay {
        hands: vec![Vec::new(); PLAYERS],
        turn: view.turn,
        last: view.last.clone(),
        passes: view.passes,
        finished: view.finished.clone(),
        table: view.table.clone(),
        played: view.played.clone(),
        pass_log: view.pass_log.clone(),
        partner_takes_lead: true,
    }
}

pub struct HeuristicBot {
    pub level: Level,
}

impl HeuristicBot {
    /// Return the low card whose loss hurts the hand plan least.
    fn choose_return(view: &View) -> Option<Card> {
        let rules = view.rules();
        let mut planner = Planner::new(&rules);
        let mut best: Option<(f32, Card)> = None;
        for &c in &view.tribute_options {
            let mut h = view.hand.clone();
            remove_cards(&mut h, &[c]);
            let cost = planner.cost(&h);
            if best.is_none_or(|(b, _)| cost < b) {
                best = Some((cost, c));
            }
        }
        best.map(|(_, c)| c)
    }
}

impl Bot<GuanDan> for HeuristicBot {
    fn decide(&mut self, view: &View, seat: Seat, rng: &mut Rng) -> Action {
        match view.phase {
            // No options: this seat has nothing to give / return (not its decision).
            Phase::Tribute => view.tribute_options.first().map_or(Action::Pass, |&card| Action::Tribute { card }),
            Phase::Return => Self::choose_return(view).map_or(Action::Pass, |card| Action::Return { card }),
            Phase::DealOver { .. } | Phase::MatchOver { .. } => Action::Next,
            Phase::Playing => {
                let rules = view.rules();
                let sit = Situation {
                    me: seat,
                    hand: &view.hand,
                    last: view.last.as_ref().map(|(s, c)| (*s, c)),
                    hand_counts: &view.hand_counts,
                    finished: &view.finished,
                    teams: Teams::Opposite,
                    close: 3,
                    follow_threshold: None,
                };
                let max_other = (0..PLAYERS).filter(|&s| s != seat as usize).map(|s| view.hand_counts[s]).max().unwrap_or(0);
                // Late in the deal, where heuristic rollouts are cheap and accurate.
                let endgame = view.hand.len() <= 10 && max_other <= 14;
                // Arena tuning: the Normal heuristic's parameters are a local optimum
                // for 掼蛋, so stronger levels keep it and add search on top.
                let base_level = if self.level == Level::Easy { Level::Easy } else { Level::Normal };
                let heuristic = heuristic_choose(&rules, &sit, base_level, rng);
                let searched = (matches!(self.level, Level::Hard | Level::Master) && endgame).then(|| {
                    // Tribute exchanges are public: the receiver holds the tribute card, the giver the return.
                    let known = view
                        .tribute
                        .iter()
                        .flat_map(|l| {
                            let a = l.receiver.zip(l.card);
                            let b = l.returned.map(|c| (l.giver, c));
                            a.into_iter().chain(b)
                        })
                        .collect();
                    let knowledge = Knowledge {
                        me: seat,
                        deck: build_deck(2, true),
                        my_hand: &view.hand,
                        played: &view.played,
                        hand_counts: &view.hand_counts,
                        known,
                        passes: &view.pass_log,
                        teams: Teams::Opposite,
                    };
                    search_move(&rules, &public_trick(view), Teams::Opposite, &knowledge, self.level, &heuristic, true, true, rng)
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::rng_from_seed;

    fn run_match(seed: u64, max_deals: u32) -> State {
        let mut rng = rng_from_seed(seed);
        let mut state = GuanDan::setup(&Options::default(), 4, &mut rng).unwrap();
        let mut steps = 0;
        while GuanDan::outcome(&state).is_none() && state.deal <= max_deals {
            let actors = GuanDan::to_act(&state);
            assert!(!actors.is_empty(), "stuck in {:?}", state.phase);
            for seat in actors {
                let view = GuanDan::view(&state, Some(seat));
                let action = GuanDan::bot(Level::Normal).decide(&view, seat, &mut rng);
                GuanDan::apply(&mut state, seat, &action, &mut rng)
                    .unwrap_or_else(|e| panic!("seed {seed} deal {}: {action:?}: {e}", state.deal));
            }
            if matches!(state.phase, Phase::Playing) {
                let held: usize = state.trick.hands.iter().map(Vec::len).sum();
                assert_eq!(held + state.trick.played.len(), 108);
            }
            steps += 1;
            assert!(steps < 100_000);
        }
        state
    }

    #[test]
    fn bots_play_deals_with_tribute() {
        for seed in 0..4 {
            let state = run_match(seed, 6);
            assert!(state.deal >= 2 || GuanDan::outcome(&state).is_some());
        }
    }

    #[test]
    fn returned_card_is_private() {
        // Find a seed where seat 3 really pays tribute (no 抗贡).
        let (mut state, mut rng) = (0..50u64)
            .find_map(|seed| {
                let mut rng = rng_from_seed(seed);
                let mut state = GuanDan::setup(&Options::default(), 4, &mut rng).unwrap();
                state.trick.finished = vec![0, 1, 2];
                finish_deal(&mut state);
                for s in 0..4 {
                    GuanDan::apply(&mut state, s, &Action::Next, &mut rng).unwrap();
                }
                (state.phase == Phase::Tribute).then_some((state, rng))
            })
            .expect("some seed has a normal tribute");
        let card = GuanDan::view(&state, Some(3)).tribute_options[0];
        GuanDan::apply(&mut state, 3, &Action::Tribute { card }, &mut rng).unwrap();
        assert_eq!(GuanDan::view(&state, Some(1)).tribute[0].card, Some(card), "tribute is shown");
        let back = GuanDan::view(&state, Some(0)).tribute_options[0];
        let events = GuanDan::apply(&mut state, 0, &Action::Return { card: back }, &mut rng).unwrap();
        let Event::Returns { links } = &events[0] else { panic!() };
        assert_eq!(links[0].returned, None, "event does not reveal the return");
        assert_eq!(GuanDan::view(&state, Some(3)).tribute[0].returned, Some(back), "giver sees it");
        assert_eq!(GuanDan::view(&state, Some(0)).tribute[0].returned, Some(back), "receiver sees it");
        assert_eq!(GuanDan::view(&state, Some(1)).tribute[0].returned, None, "others don't");
    }

    #[test]
    fn upgrade_table() {
        let mut rng = rng_from_seed(9);
        let mut state = GuanDan::setup(&Options::default(), 4, &mut rng).unwrap();
        for (finished, up) in [(vec![0, 2], 3u8), (vec![1, 0, 3], 2), (vec![2, 1, 3], 1)] {
            state.levels = [2, 2];
            state.banker = 0;
            state.trick.finished = finished.clone();
            let evs = finish_deal(&mut state);
            let Event::DealOver { result } = &evs[0] else { panic!() };
            assert_eq!(result.upgrade, up, "{finished:?}");
            assert_eq!(result.levels_after[team(finished[0])], 2 + up);
        }
    }

    #[test]
    fn winning_on_own_a_ends_match() {
        let mut rng = rng_from_seed(3);
        let mut state = GuanDan::setup(&Options::default(), 4, &mut rng).unwrap();
        state.levels = [ACE, 5];
        state.banker = 0;
        state.trick.finished = vec![0, 2];
        finish_deal(&mut state);
        assert_eq!(GuanDan::outcome(&state).unwrap().scores, vec![1, -1, 1, -1]);

        // 1·4 名 on A is a failed attempt, not a win.
        let mut state = GuanDan::setup(&Options::default(), 4, &mut rng).unwrap();
        state.levels = [ACE, 5];
        state.banker = 0;
        state.trick.finished = vec![0, 1, 3];
        finish_deal(&mut state);
        assert!(GuanDan::outcome(&state).is_none());
        assert_eq!(state.a_fails[0], 1);
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;
    use pc_core::rng_from_seed;
    use rand::Rng as _;

    fn hints(view: &View) -> Vec<Combo> {
        serde_json::from_value(GuanDan::query(view, &json!({"type": "hints"})).unwrap()).unwrap()
    }

    fn random_action(view: &View, rng: &mut Rng) -> Action {
        let pick = |v: &[Card], rng: &mut Rng| v[rng.gen_range(0..v.len())];
        match view.phase {
            Phase::Tribute => Action::Tribute { card: pick(&view.tribute_options, rng) },
            Phase::Return => Action::Return { card: pick(&view.tribute_options, rng) },
            Phase::DealOver { .. } | Phase::MatchOver { .. } => Action::Next,
            Phase::Playing => {
                let mut options: Vec<Action> = hints(view).into_iter().map(|combo| Action::Play { combo }).collect();
                if view.last.is_some() {
                    // Passing is common in real play; weight it so tricks end.
                    options.extend([Action::Pass, Action::Pass, Action::Pass]);
                    if options.len() > 3 && rng.gen_bool(0.5) {
                        // Prefer non-bomb answers half the time, like real players.
                        options.retain(|a| !matches!(a, Action::Play { combo } if combo.is_bomb()));
                    }
                }
                assert!(!options.is_empty(), "no legal action when leading");
                options[rng.gen_range(0..options.len())].clone()
            }
        }
    }

    fn check_view(state: &State, seat: Seat) -> View {
        let v = GuanDan::view(state, Some(seat));
        assert_eq!(v.hand, state.trick.hands[seat as usize]);
        for l in &v.tribute {
            if state.phase == Phase::Tribute && l.giver != seat {
                assert_eq!(l.card, None, "others' tribute picks are hidden");
            }
            if l.giver != seat && l.receiver != Some(seat) {
                assert_eq!(l.returned, None, "還贡 is face down");
            }
        }
        let acting = GuanDan::to_act(state).contains(&seat);
        match state.phase {
            Phase::Tribute | Phase::Return => assert_eq!(!v.tribute_options.is_empty(), acting),
            _ => assert!(v.tribute_options.is_empty()),
        }
        v
    }

    /// Helpers and bots on any seat's view must never panic; on the acting
    /// seat their actions must be accepted.
    fn probe(state: &State, seat: Seat, step: usize, rng: &mut Rng) {
        let acting = GuanDan::to_act(state).contains(&seat);
        let view = GuanDan::view(state, Some(seat));
        for q in [json!({"type": "arrange"}), json!({"type": "counter"}), json!({"type": "hints"})] {
            GuanDan::query(&view, &q).unwrap();
        }
        assert!(GuanDan::query(&view, &json!({"type": "what"})).is_err());
        for h in hints(&view).iter().take(3) {
            let m: Vec<Combo> =
                serde_json::from_value(GuanDan::query(&view, &json!({"type": "match", "cards": h.cards})).unwrap()).unwrap();
            assert!(m.iter().any(|c| c.same_play(h)), "match finds hinted {h:?}");
        }
        if let Some(ctx) = GuanDan::llm_context(&view, seat) {
            assert!(!ctx.options.is_empty(), "{:?}", state.phase);
            if acting {
                let o = &ctx.options[rng.gen_range(0..ctx.options.len())];
                let a: Action = serde_json::from_value(o.action.clone()).unwrap();
                GuanDan::apply(&mut state.clone(), seat, &a, rng).unwrap_or_else(|e| panic!("llm option {a:?}: {e}"));
            }
        }
        let mut levels = vec![Level::Easy, Level::Normal];
        if step.is_multiple_of(50) {
            levels.push(Level::Hard);
        }
        if step.is_multiple_of(500) {
            levels.push(Level::Master);
        }
        for level in levels {
            let a = GuanDan::bot(level).decide(&view, seat, rng);
            if acting {
                GuanDan::apply(&mut state.clone(), seat, &a, rng).unwrap_or_else(|e| panic!("{level:?} bot {a:?}: {e}"));
            }
        }
    }

    fn run(seed: u64, opts: &Options, max_deals: u32) -> State {
        let mut rng = rng_from_seed(seed);
        let mut state = GuanDan::setup(opts, 4, &mut rng).unwrap();
        let mut steps = 0;
        while GuanDan::outcome(&state).is_none() && state.deal <= max_deals {
            let actors = GuanDan::to_act(&state);
            assert!(!actors.is_empty(), "seed {seed}: stuck in {:?}", state.phase);
            for seat in actors {
                let view = check_view(&state, seat);
                if steps % 11 == 0 {
                    probe(&state, seat, steps, &mut rng);
                    probe(&state, (seat + 1) % 4, steps + 1, &mut rng);
                }
                if steps % 5 == 0 {
                    let before = serde_json::to_value(&state).unwrap();
                    let other = (0..4).find(|s| !GuanDan::to_act(&state).contains(s));
                    // (A repeated `Next` is an idempotent no-op, so only check the other phases.)
                    if let Some(o) = other.filter(|_| !matches!(state.phase, Phase::DealOver { .. })) {
                        let a = random_action(&view, &mut rng);
                        let r = GuanDan::apply(&mut state, o, &a, &mut rng);
                        assert!(r.is_err(), "seat {o} not to act: {a:?} accepted in {:?}", state.phase);
                    }
                    assert!(GuanDan::apply(&mut state, 7, &Action::Next, &mut rng).is_err());
                    assert_eq!(serde_json::to_value(&state).unwrap(), before, "rejected actions leave no trace");
                }
                let action = random_action(&view, &mut rng);
                GuanDan::apply(&mut state, seat, &action, &mut rng)
                    .unwrap_or_else(|e| panic!("seed {seed} deal {}: legal {action:?} rejected: {e}", state.deal));
            }
            let held: usize = state.trick.hands.iter().map(Vec::len).sum();
            assert_eq!(held + state.trick.played.len(), 108, "seed {seed}: cards conserved");
            assert!(state.levels.iter().all(|l| (2..=ACE).contains(l)));
            steps += 1;
            assert!(steps < 100_000, "seed {seed}: no progress");
        }
        state
    }

    #[test]
    fn random_play_is_always_accepted() {
        for seed in 0..12u64 {
            let opts = Options {
                start_level: [2, 7, 12, 13][seed as usize % 4],
                a_fail_limit: [3, 1, 0][seed as usize % 3],
                tribute: seed % 5 != 4,
            };
            run(seed, &opts, 4);
        }
    }

    #[test]
    fn random_matches_terminate() {
        for seed in 100..106u64 {
            let opts = Options { start_level: 13 + (seed % 2) as u8, a_fail_limit: [3, 1, 0][seed as usize % 3], tribute: true };
            let state = run(seed, &opts, 200);
            let out = GuanDan::outcome(&state).unwrap_or_else(|| panic!("seed {seed}: match over in 200 deals"));
            assert_eq!(out.scores.iter().sum::<i64>(), 0);
        }
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;
    use pc_core::{cards, rng_from_seed};

    fn fresh(opts: &Options, seed: u64) -> (State, Rng) {
        let mut rng = rng_from_seed(seed);
        let state = GuanDan::setup(opts, 4, &mut rng).unwrap();
        (state, rng)
    }

    /// End the current deal with `finished` and have everyone press Next.
    fn next_deal_with(state: &mut State, finished: Vec<Seat>, rng: &mut Rng) -> Vec<Event> {
        state.trick.finished = finished;
        finish_deal(state);
        for s in 0..3 {
            assert!(GuanDan::apply(state, s, &Action::Next, rng).unwrap().is_empty());
        }
        GuanDan::apply(state, 3, &Action::Next, rng).unwrap()
    }

    #[test]
    fn setup_and_meta() {
        let mut rng = rng_from_seed(0);
        for p in [0, 3, 5, 8] {
            assert!(matches!(GuanDan::setup(&Options::default(), p, &mut rng), Err(RuleError::BadInput(_))));
        }
        for level in [0, 1, 15, 200] {
            let o = Options { start_level: level, ..Options::default() };
            assert!(matches!(GuanDan::setup(&o, 4, &mut rng), Err(RuleError::BadInput(_))));
        }
        let m = GuanDan::meta();
        assert_eq!((m.id.as_str(), m.min_players, m.max_players, m.teams), ("guandan", 4, 4, true));
        let (state, _) = fresh(&Options { start_level: 9, ..Options::default() }, 1);
        assert_eq!(state.level(), 9);
        assert_eq!(state.phase, Phase::Playing, "no tribute on the first deal");
        assert!(state.trick.hands.iter().all(|h| h.len() == 27));
        assert_eq!(GuanDan::hands(&state), state.trick.hands);
        assert_eq!(GuanDan::to_act(&state), vec![state.trick.turn]);
        assert_eq!(team(3), 1);
        assert_eq!(partner(1), 3);
    }

    #[test]
    fn wrong_phase_and_bad_tribute_cards() {
        let (mut state, mut rng) = fresh(&Options::default(), 2);
        let (card, turn) = (state.trick.hands[0][0], state.trick.turn);
        for a in [Action::Tribute { card }, Action::Return { card }, Action::Next] {
            assert!(matches!(GuanDan::apply(&mut state, turn, &a, &mut rng), Err(RuleError::Illegal(_))));
        }
        // Normal tribute from seat 3 (find a seed without 抗贡).
        let (mut state, mut rng) = tribute_state(vec![0, 1, 2]);
        assert_eq!(GuanDan::to_act(&state), vec![3]);
        let hand3 = state.trick.hands[3].clone();
        let best = tribute_candidates(&state.rules(), &hand3);
        let low = *hand3.iter().find(|c| !best.contains(c)).unwrap();
        assert!(matches!(GuanDan::apply(&mut state, 3, &Action::Tribute { card: low }, &mut rng), Err(RuleError::Illegal(_))));
        assert_eq!(GuanDan::apply(&mut state, 0, &Action::Tribute { card: best[0] }, &mut rng).unwrap_err(), RuleError::NotYourTurn);
        assert_eq!(GuanDan::apply(&mut state, 9, &Action::Tribute { card: best[0] }, &mut rng).unwrap_err(), RuleError::NotYourTurn);
        assert!(GuanDan::apply(&mut state, 3, &Action::Pass, &mut rng).is_err());
        // 进贡 options / LLM options in the tribute phase.
        let v = GuanDan::view(&state, Some(3));
        assert_eq!(v.tribute_options, best);
        let ctx = GuanDan::llm_context(&v, 3).unwrap();
        assert!(ctx.options.iter().all(|o| o.label.starts_with("进贡")));
        assert!(GuanDan::llm_context(&GuanDan::view(&state, Some(1)), 1).is_none(), "seat 1 has nothing to do");
        assert_eq!(GuanDan::bot(Level::Normal).decide(&GuanDan::view(&state, Some(1)), 1, &mut rng), Action::Pass);
        let evs = GuanDan::apply(&mut state, 3, &Action::Tribute { card: best[0] }, &mut rng).unwrap();
        let Event::Tributes { links } = &evs[0] else { panic!("{evs:?}") };
        assert_eq!(links[0].receiver, Some(0));
        assert!(state.trick.hands[0].contains(&best[0]));
        assert_eq!(state.phase, Phase::Return);
        assert_eq!(GuanDan::to_act(&state), vec![0]);
        // 还贡: a card above 10 is refused when low cards exist.
        let hand0 = state.trick.hands[0].clone();
        let ok = return_candidates(&state.rules(), &hand0);
        if let Some(&high) = hand0.iter().find(|c| !ok.contains(c)) {
            assert!(matches!(GuanDan::apply(&mut state, 0, &Action::Return { card: high }, &mut rng), Err(RuleError::Illegal(_))));
        }
        assert_eq!(GuanDan::apply(&mut state, 3, &Action::Return { card: ok[0] }, &mut rng).unwrap_err(), RuleError::NotYourTurn);
        assert_eq!(GuanDan::apply(&mut state, 8, &Action::Return { card: ok[0] }, &mut rng).unwrap_err(), RuleError::NotYourTurn);
        let v = GuanDan::view(&state, Some(0));
        let ctx = GuanDan::llm_context(&v, 0).unwrap();
        assert!(ctx.options.iter().all(|o| o.label.starts_with("还贡")));
        assert_eq!(GuanDan::bot(Level::Easy).decide(&GuanDan::view(&state, Some(2)), 2, &mut rng), Action::Pass);
        let Action::Return { card } = GuanDan::bot(Level::Normal).decide(&v, 0, &mut rng) else { panic!() };
        assert!(ok.contains(&card));
        GuanDan::apply(&mut state, 0, &Action::Return { card }, &mut rng).unwrap();
        assert_eq!(state.phase, Phase::Playing);
        assert_eq!(state.trick.turn, 3, "the tribute payer leads");
        assert!(state.trick.hands.iter().all(|h| h.len() == 27));
    }

    /// A state right after `finished` ended the first deal, in a real tribute phase.
    fn tribute_state(finished: Vec<Seat>) -> (State, Rng) {
        (0..200u64)
            .find_map(|seed| {
                let (mut state, mut rng) = fresh(&Options::default(), seed);
                next_deal_with(&mut state, finished.clone(), &mut rng);
                (state.phase == Phase::Tribute).then_some((state, rng))
            })
            .expect("some seed has a normal tribute")
    }

    #[test]
    fn double_down_pays_two_tributes() {
        let (mut state, mut rng) = tribute_state(vec![0, 2]);
        let mut acting = GuanDan::to_act(&state);
        acting.sort();
        assert_eq!(acting, vec![1, 3]);
        // Giver 1 picks first; its pick stays hidden from the others until settled.
        let c1 = GuanDan::view(&state, Some(1)).tribute_options[0];
        assert!(GuanDan::apply(&mut state, 1, &Action::Tribute { card: c1 }, &mut rng).unwrap().is_empty());
        assert!(GuanDan::view(&state, Some(3)).tribute.iter().all(|l| l.card.is_none()));
        assert_eq!(GuanDan::to_act(&state), vec![3]);
        let c3 = GuanDan::view(&state, Some(3)).tribute_options[0];
        GuanDan::apply(&mut state, 3, &Action::Tribute { card: c3 }, &mut rng).unwrap();
        let rules = state.rules();
        let big = if rules.order(c1) >= rules.order(c3) { 1 } else { 3 };
        let link_of = |g: Seat| state.tribute.iter().find(|l| l.giver == g).unwrap().clone();
        assert_eq!(link_of(big).receiver, Some(0), "larger tribute (or seat after 上游 on a tie) goes to 上游");
        assert_eq!(link_of(4 - big).receiver, Some(2));
        assert_eq!(state.pending_leader, big);
        let mut acting = GuanDan::to_act(&state);
        acting.sort();
        assert_eq!(acting, vec![0, 2]);
        for s in [2, 0] {
            let card = GuanDan::view(&state, Some(s)).tribute_options[0];
            GuanDan::apply(&mut state, s, &Action::Return { card }, &mut rng).unwrap();
        }
        assert_eq!(state.trick.turn, big);
    }

    #[test]
    fn tribute_tie_break_and_order() {
        // settle_tribute directly with chosen cards.
        let (state, _) = tribute_state(vec![1, 3]);
        let hi = Card::BIG_JOKER;
        let lo = Card::new(3, pc_core::Suit::Spades);
        for (c0, c2, big) in [(hi, lo, 0u8), (lo, hi, 2), (hi, hi, 2)] {
            let mut s = state.clone();
            s.trick.hands[0].push(c0);
            s.trick.hands[2].push(c2);
            for l in &mut s.tribute {
                l.card = Some(if l.giver == 0 { c0 } else { c2 });
            }
            settle_tribute(&mut s);
            let to_winner = s.tribute.iter().find(|l| l.receiver == Some(1)).unwrap().giver;
            assert_eq!(to_winner, big, "{c0} vs {c2}: ranking[0]=1, seat 2 follows it");
            assert_eq!(s.pending_leader, big);
        }
    }

    #[test]
    fn anti_tribute_with_both_big_jokers() {
        // Give the payer both big jokers before the tribute decision.
        let (mut state, _) = fresh(&Options::default(), 4);
        state.trick.finished = vec![0, 1, 2];
        finish_deal(&mut state);
        state.phase = Phase::DealOver { ready: vec![true; 4] };
        state.last_result.as_mut().unwrap().ranking = vec![0, 1, 2, 3];
        // Deal until seat 3 happens to hold both 大王.
        for seed in 0..500u64 {
            let mut s = state.clone();
            let mut r = rng_from_seed(seed);
            let evs = start_deal(&mut s, &mut r);
            if evs.iter().any(|e| matches!(e, Event::AntiTribute { .. })) {
                assert_eq!(s.phase, Phase::Playing);
                assert_eq!(s.trick.turn, 0, "上游 leads after 抗贡");
                assert_eq!(s.trick.hands[3].iter().filter(|c| c.rank == BIG_JOKER).count(), 2);
                return;
            }
        }
        panic!("no 抗贡 in 500 deals");
    }

    #[test]
    fn double_down_anti_tribute_counts_both_payers() {
        let (state, _) = fresh(&Options::default(), 5);
        let mut base = state.clone();
        base.trick.finished = vec![0, 2];
        finish_deal(&mut base);
        let found = (0..2000u64).any(|seed| {
            let mut s = base.clone();
            let evs = start_deal(&mut s, &mut rng_from_seed(seed));
            let split = s.trick.hands[1].iter().filter(|c| c.rank == BIG_JOKER).count() == 1
                && s.trick.hands[3].iter().filter(|c| c.rank == BIG_JOKER).count() == 1;
            if split {
                assert!(matches!(&evs[1], Event::AntiTribute { seats } if seats == &vec![1, 3]));
            }
            split
        });
        assert!(found);
    }

    #[test]
    fn no_tribute_option_and_leader() {
        let opts = Options { tribute: false, ..Options::default() };
        let (mut state, mut rng) = fresh(&opts, 6);
        let evs = next_deal_with(&mut state, vec![2, 1, 0], &mut rng);
        assert!(matches!(evs[0], Event::Deal { deal: 2, banker: 0, .. }));
        assert_eq!(state.phase, Phase::Playing);
        assert_eq!(state.trick.turn, 2, "上游 leads without tribute");
        assert_eq!(state.levels, [4, 2], "1·3 名: +2");
    }

    #[test]
    fn a_fail_limit_resets_level() {
        for (limit, fails_to_reset) in [(1u8, 1u8), (3, 3)] {
            let opts = Options { a_fail_limit: limit, ..Options::default() };
            let (mut state, _) = fresh(&opts, 7);
            state.levels = [ACE, 4];
            state.banker = 0;
            for i in 1..=fails_to_reset {
                state.banker = 0;
                state.trick.finished = vec![1, 3]; // opponents win 双上
                finish_deal(&mut state);
                if i < fails_to_reset {
                    assert_eq!(state.levels[0], ACE);
                    assert_eq!(state.a_fails[0], i);
                }
            }
            assert_eq!(state.levels[0], 2, "limit {limit}: back to 2");
            assert_eq!(state.a_fails[0], 0);
        }
        // 0 = never drop back.
        let (mut state, _) = fresh(&Options { a_fail_limit: 0, ..Options::default() }, 7);
        for _ in 0..5 {
            state.levels[0] = ACE;
            state.banker = 0;
            state.trick.finished = vec![1, 3];
            finish_deal(&mut state);
        }
        assert_eq!(state.levels[0], ACE);
        assert_eq!(state.a_fails[0], 5);
        // Levels cap at A for the non-banker team.
        let (mut state, _) = fresh(&Options::default(), 8);
        state.levels = [5, 13];
        state.banker = 0;
        state.trick.finished = vec![1, 3];
        finish_deal(&mut state);
        assert_eq!(state.levels[1], ACE);
        assert!(GuanDan::outcome(&state).is_none(), "reaching A is not winning");
    }

    #[test]
    fn outcome_for_team_one_and_match_over_phase() {
        let (mut state, mut rng) = fresh(&Options::default(), 9);
        state.levels = [5, ACE];
        state.banker = 1;
        state.trick.finished = vec![3, 1];
        let evs = finish_deal(&mut state);
        assert!(evs.iter().any(|e| matches!(e, Event::MatchOver { winner: 1 })));
        let out = GuanDan::outcome(&state).unwrap();
        assert_eq!(out.scores, vec![-1, 1, -1, 1]);
        assert_eq!(out.ranking, vec![1, 3, 0, 2]);
        assert!(out.summary.contains("东西"));
        assert!(GuanDan::to_act(&state).is_empty());
        assert!(GuanDan::apply(&mut state, 0, &Action::Next, &mut rng).is_err());
        let v = GuanDan::view(&state, Some(0));
        assert!(GuanDan::llm_context(&v, 0).is_none());
        assert_eq!(GuanDan::bot(Level::Normal).decide(&v, 0, &mut rng), Action::Next);
    }

    #[test]
    fn playing_llm_context_and_queries() {
        let (mut state, mut rng) = fresh(&Options::default(), 10);
        state.trick = TrickPlay::new(vec![cards("3S 3H 4S"), cards("5S 6S"), cards("7S 8S"), cards("9S TS")], 0, true);
        let v = GuanDan::view(&state, Some(0));
        let ctx = GuanDan::llm_context(&v, 0).unwrap();
        assert!(ctx.rules.contains("掼蛋"));
        assert!(ctx.situation.contains("无（你领出）"));
        assert!(ctx.situation.contains("队友"));
        assert!(GuanDan::llm_context(&GuanDan::view(&state, Some(1)), 1).is_none(), "not seat 1's turn");
        let combo = state.rules().classify(&cards("3S")).remove(0);
        GuanDan::apply(&mut state, 0, &Action::Play { combo }, &mut rng).unwrap();
        let ctx = GuanDan::llm_context(&GuanDan::view(&state, Some(1)), 1).unwrap();
        assert!(ctx.options[0].label.contains("pass"));
        assert!(ctx.situation.contains("座位0 出"));
        let arranged: Vec<Card> =
            serde_json::from_value(GuanDan::query(&GuanDan::view(&state, Some(0)), &json!({"type": "arrange"})).unwrap()).unwrap();
        assert_eq!(arranged, cards("4S 3H"));
        assert!(GuanDan::query(&v, &json!(42)).is_err());
        assert_eq!(describe(&state.trick.last.clone().unwrap().1), "Single: 3S");
        // Hard / Master bots search in the endgame and pick legal plays.
        for level in [Level::Hard, Level::Master] {
            let v = GuanDan::view(&state, Some(1));
            let a = GuanDan::bot(level).decide(&v, 1, &mut rng);
            GuanDan::apply(&mut state.clone(), 1, &a, &mut rng).unwrap();
        }
    }
}
