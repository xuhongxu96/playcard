//! No-limit Texas Hold'em for 2–9 players, cash or tournament (rising blinds).

pub mod bot;
pub mod eval;

use pc_core::card::build_deck;
use pc_core::{illegal, Bot, Card, Game, GameMeta, Level, LlmContext, LlmOption, Outcome, Rng, RuleError, Seat};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

pub type Chips = i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "HoldemMode")]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Fixed blinds; the match ends after `max_hands` or when one player has all chips.
    Cash,
    /// Blinds step up every `blind_up_every` hands; last player standing wins.
    Tournament,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "HoldemOptions")]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub mode: Mode,
    pub starting_stack: Chips,
    pub small_blind: Chips,
    pub big_blind: Chips,
    pub ante: Chips,
    pub max_hands: u32,
    pub blind_up_every: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            mode: Mode::Tournament,
            starting_stack: 2000,
            small_blind: 10,
            big_blind: 20,
            ante: 0,
            max_hands: 100,
            blind_up_every: 10,
        }
    }
}

/// Tournament blind multipliers (×10 to keep integers): 1, 1.5, 2.5, 5, 7.5, 10, 15, 20, 30, 50…
const BLIND_STEPS_X10: [Chips; 12] = [10, 15, 25, 50, 75, 100, 150, 200, 300, 500, 750, 1000];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Street {
    Preflop,
    Flop,
    Turn,
    River,
    Showdown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "HoldemAction")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    Fold,
    Check,
    Call,
    /// Bet or raise so that this player's total bet on the street becomes `to`.
    Raise { to: Chips },
    AllIn,
    Next,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PlayerStats {
    pub hands: u32,
    pub vpip: u32,
    pub pfr: u32,
    pub aggressive: u32,
    pub passive: u32,
}

impl PlayerStats {
    pub fn vpip_rate(&self) -> f32 {
        if self.hands == 0 {
            0.5
        } else {
            self.vpip as f32 / self.hands as f32
        }
    }
    pub fn pfr_rate(&self) -> f32 {
        if self.hands == 0 {
            0.2
        } else {
            self.pfr as f32 / self.hands as f32
        }
    }
    pub fn aggression(&self) -> f32 {
        (self.aggressive as f32 + 1.0) / (self.passive as f32 + 1.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Player {
    pub stack: Chips,
    pub bet: Chips,
    pub committed: Chips,
    pub folded: bool,
    pub all_in: bool,
    pub busted: bool,
    pub hole: Vec<Card>,
    pub stats: PlayerStats,
    // Per-hand flags for stats.
    #[serde(skip)]
    #[ts(skip)]
    vpip_hand: bool,
    #[serde(skip)]
    #[ts(skip)]
    pfr_hand: bool,
}

impl Player {
    fn in_hand(&self) -> bool {
        !self.busted && !self.folded
    }
    fn can_act(&self) -> bool {
        self.in_hand() && !self.all_in
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub seat: Seat,
    pub street: Street,
    pub action: Action,
    /// Total bet after the action (0 for fold/check).
    pub amount: Chips,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PotResult {
    pub amount: Chips,
    pub winners: Vec<Seat>,
    pub hand_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct HandResult {
    pub hand_no: u32,
    pub pots: Vec<PotResult>,
    pub net: Vec<Chips>,
    pub board: Vec<Card>,
    /// Hole cards shown at showdown, with hand names.
    pub shown: Vec<Option<(Vec<Card>, String)>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "HoldemPhase")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Phase {
    Betting,
    HandOver { ready: Vec<bool> },
    MatchOver,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export, rename = "HoldemEvent")]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    HandStart { hand_no: u32, button: Seat, small_blind: Chips, big_blind: Chips },
    Acted { entry: LogEntry },
    Street { street: Street, board: Vec<Card> },
    HandOver { result: HandResult },
    MatchOver,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub opts: Options,
    pub players: Vec<Player>,
    pub button: Seat,
    pub deck: Vec<Card>,
    pub board: Vec<Card>,
    pub street: Street,
    pub turn: Option<Seat>,
    pub current_bet: Chips,
    pub min_raise: Chips,
    pub pending: Vec<bool>,
    /// Players who already acted and then faced only an incomplete (short
    /// all-in) raise: they may call or fold but not re-raise.
    #[serde(default)]
    pub raise_closed: Vec<bool>,
    pub hand_no: u32,
    pub blinds: (Chips, Chips),
    pub phase: Phase,
    pub log: Vec<LogEntry>,
    pub last_result: Option<HandResult>,
    pub start_stacks: Vec<Chips>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Legal {
    pub can_check: bool,
    pub to_call: Chips,
    /// `None` when raising is impossible.
    pub min_raise_to: Option<Chips>,
    pub max_raise_to: Chips,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export, rename = "HoldemView")]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub me: Option<Seat>,
    pub opts: Options,
    /// Hole cards are only present for the viewer (and for shown hands at showdown).
    pub players: Vec<Player>,
    pub button: Seat,
    pub board: Vec<Card>,
    pub street: Street,
    pub turn: Option<Seat>,
    pub pot: Chips,
    pub current_bet: Chips,
    pub min_raise: Chips,
    pub hand_no: u32,
    pub blinds: (Chips, Chips),
    pub phase: Phase,
    pub log: Vec<LogEntry>,
    pub last_result: Option<HandResult>,
    pub legal: Option<Legal>,
}

impl View {
    pub fn pot(&self) -> Chips {
        self.pot
    }
}

pub struct Holdem;

impl State {
    fn n(&self) -> usize {
        self.players.len()
    }

    fn next_where(&self, from: Seat, pred: impl Fn(&Player) -> bool) -> Option<Seat> {
        let n = self.n() as Seat;
        (1..=n).map(|d| (from + d) % n).find(|&s| pred(&self.players[s as usize]))
    }

    fn alive(&self) -> usize {
        self.players.iter().filter(|p| !p.busted).count()
    }

    pub fn legal(&self, seat: Seat) -> Option<Legal> {
        if self.phase != Phase::Betting || self.turn != Some(seat) {
            return None;
        }
        let p = &self.players[seat as usize];
        let to_call = (self.current_bet - p.bet).min(p.stack);
        let max_to = p.bet + p.stack;
        // A raise needs chips beyond the call and someone left to face it.
        let others_can_act = self.players.iter().enumerate().any(|(i, o)| i != seat as usize && o.can_act());
        let min_to = (self.current_bet + self.min_raise).min(max_to);
        let closed = self.raise_closed.get(seat as usize).copied().unwrap_or(false);
        let can_raise = max_to > self.current_bet && (others_can_act || self.current_bet == 0) && !closed;
        Some(Legal {
            can_check: to_call == 0,
            to_call,
            min_raise_to: can_raise.then_some(min_to),
            max_raise_to: max_to,
        })
    }

    fn put(&mut self, seat: Seat, amount: Chips) {
        let p = &mut self.players[seat as usize];
        let amount = amount.min(p.stack);
        p.stack -= amount;
        p.bet += amount;
        p.committed += amount;
        if p.stack == 0 {
            p.all_in = true;
        }
    }
}

fn start_hand(state: &mut State, rng: &mut Rng) -> Vec<Event> {
    state.hand_no += 1;
    if state.opts.mode == Mode::Tournament {
        let step = ((state.hand_no - 1) / state.opts.blind_up_every.max(1)) as usize;
        let mul = BLIND_STEPS_X10[step.min(BLIND_STEPS_X10.len() - 1)];
        state.blinds = (state.opts.small_blind * mul / 10, state.opts.big_blind * mul / 10);
    }
    let mut deck = build_deck(1, false);
    deck.shuffle(rng);
    for p in &mut state.players {
        p.busted = p.stack <= 0;
        p.bet = 0;
        p.committed = 0;
        p.folded = false;
        p.all_in = false;
        p.hole.clear();
        p.vpip_hand = false;
        p.pfr_hand = false;
        if !p.busted {
            p.stats.hands += 1;
            p.hole = vec![deck.pop().unwrap(), deck.pop().unwrap()];
        }
    }
    state.start_stacks = state.players.iter().map(|p| p.stack).collect();
    if state.hand_no > 1 {
        state.button = state.next_where(state.button, |p| !p.busted).unwrap_or(state.button);
    } else if state.players[state.button as usize].busted {
        state.button = state.next_where(state.button, |p| !p.busted).unwrap();
    }
    let heads_up = state.alive() == 2;
    let sb = if heads_up { state.button } else { state.next_where(state.button, |p| !p.busted).unwrap() };
    let bb = state.next_where(sb, |p| !p.busted).unwrap();
    let ante = state.opts.ante;
    if ante > 0 {
        for s in 0..state.n() as Seat {
            if !state.players[s as usize].busted {
                state.put(s, ante);
                state.players[s as usize].bet = 0;
            }
        }
    }
    let (small, big) = state.blinds;
    state.put(sb, small);
    state.put(bb, big);
    state.deck = deck;
    state.board.clear();
    state.street = Street::Preflop;
    state.current_bet = big;
    state.min_raise = big;
    state.log.clear();
    state.phase = Phase::Betting;
    state.pending = state.players.iter().map(Player::can_act).collect();
    state.raise_closed = vec![false; state.players.len()];
    state.turn = state.next_where(bb, Player::can_act);
    let mut events = vec![Event::HandStart { hand_no: state.hand_no, button: state.button, small_blind: small, big_blind: big }];
    events.extend(advance_if_settled(state));
    events
}

/// After an action: pick the next actor, or close the street / hand.
fn after_action(state: &mut State, seat: Seat) -> Vec<Event> {
    if state.players.iter().filter(|p| p.in_hand()).count() == 1 {
        return finish_hand(state);
    }
    let n = state.n() as Seat;
    state.turn = (1..=n)
        .map(|d| (seat + d) % n)
        .find(|&s| state.pending[s as usize] && state.players[s as usize].can_act());
    advance_if_settled(state)
}

fn advance_if_settled(state: &mut State) -> Vec<Event> {
    let mut events = Vec::new();
    loop {
        if state.turn.is_some_and(|s| state.pending[s as usize] && state.players[s as usize].can_act()) {
            return events;
        }
        if state.players.iter().filter(|p| p.in_hand()).count() == 1 {
            events.extend(finish_hand(state));
            return events;
        }
        // Street over.
        for p in &mut state.players {
            p.bet = 0;
        }
        state.current_bet = 0;
        state.min_raise = state.blinds.1;
        let deal = |state: &mut State, k: usize| {
            for _ in 0..k {
                let c = state.deck.pop().unwrap();
                state.board.push(c);
            }
        };
        state.street = match state.street {
            Street::Preflop => {
                deal(state, 3);
                Street::Flop
            }
            Street::Flop => {
                deal(state, 1);
                Street::Turn
            }
            Street::Turn => {
                deal(state, 1);
                Street::River
            }
            Street::River | Street::Showdown => {
                state.street = Street::Showdown;
                events.extend(finish_hand(state));
                return events;
            }
        };
        events.push(Event::Street { street: state.street, board: state.board.clone() });
        let actors = state.players.iter().filter(|p| p.can_act()).count();
        state.pending = state.players.iter().map(|p| p.can_act() && actors > 1).collect();
        state.raise_closed = vec![false; state.players.len()];
        state.turn = if actors > 1 { state.next_where(state.button, Player::can_act) } else { None };
    }
}

fn finish_hand(state: &mut State) -> Vec<Event> {
    let n = state.n();
    state.turn = None;
    let contenders: Vec<Seat> = (0..n as Seat).filter(|&s| state.players[s as usize].in_hand()).collect();
    let showdown = contenders.len() > 1;
    if showdown {
        while state.board.len() < 5 {
            let c = state.deck.pop().unwrap();
            state.board.push(c);
        }
        state.street = Street::Showdown;
    }
    let values: Vec<u32> = (0..n)
        .map(|s| {
            let p = &state.players[s];
            if p.in_hand() && showdown {
                let mut seven = p.hole.clone();
                seven.extend_from_slice(&state.board);
                eval::evaluate(&seven)
            } else {
                0
            }
        })
        .collect();
    // Side pots by contribution level.
    let mut levels: Vec<Chips> = state.players.iter().map(|p| p.committed).filter(|&c| c > 0).collect();
    levels.sort_unstable();
    levels.dedup();
    let mut pots = Vec::new();
    let mut prev = 0;
    let mut carry = 0;
    for level in levels {
        let amount: Chips = state.players.iter().map(|p| p.committed.min(level) - p.committed.min(prev)).sum::<Chips>() + carry;
        prev = level;
        let eligible: Vec<Seat> = contenders
            .iter()
            .copied()
            .filter(|&s| state.players[s as usize].committed >= level)
            .collect();
        if eligible.is_empty() {
            carry = amount;
            continue;
        }
        carry = 0;
        let best = eligible.iter().map(|&s| values[s as usize]).max().unwrap();
        let mut winners: Vec<Seat> = eligible.into_iter().filter(|&s| values[s as usize] == best).collect();
        // Odd chips go to the first winner left of the button.
        winners.sort_by_key(|&s| (s as usize + n - state.button as usize - 1) % n);
        let share = amount / winners.len() as Chips;
        let odd = amount - share * winners.len() as Chips;
        for (i, &w) in winners.iter().enumerate() {
            state.players[w as usize].stack += share + if i == 0 { odd } else { 0 };
        }
        pots.push(PotResult {
            amount,
            winners,
            hand_name: showdown.then(|| eval::category_name_zh(best).to_string()),
        });
    }
    if carry > 0 {
        if let Some(p) = pots.last_mut() {
            let w = p.winners[0];
            p.amount += carry;
            state.players[w as usize].stack += carry;
        }
    }
    // Merge consecutive pots with identical winners for display.
    let mut merged: Vec<PotResult> = Vec::new();
    for p in pots {
        match merged.last_mut() {
            Some(last) if last.winners == p.winners => last.amount += p.amount,
            _ => merged.push(p),
        }
    }
    for p in &mut state.players {
        p.bet = 0;
        if p.stack == 0 {
            p.busted = true;
        }
    }
    let result = HandResult {
        hand_no: state.hand_no,
        pots: merged,
        net: (0..n).map(|s| state.players[s].stack - state.start_stacks[s]).collect(),
        board: state.board.clone(),
        shown: (0..n)
            .map(|s| {
                let p = &state.players[s];
                (showdown && contenders.contains(&(s as Seat)))
                    .then(|| (p.hole.clone(), eval::category_name_zh(values[s]).to_string()))
            })
            .collect(),
    };
    state.last_result = Some(result.clone());
    let mut events = vec![Event::HandOver { result }];
    let over = state.alive() <= 1 || (state.opts.mode == Mode::Cash && state.hand_no >= state.opts.max_hands);
    if over {
        state.phase = Phase::MatchOver;
        events.push(Event::MatchOver);
    } else {
        state.phase = Phase::HandOver { ready: state.players.iter().map(|p| p.busted).collect() };
    }
    events
}

impl Game for Holdem {
    type Options = Options;
    type State = State;
    type View = View;
    type Action = Action;
    type Event = Event;

    fn meta() -> GameMeta {
        GameMeta {
            id: "texas-holdem".into(),
            name_zh: "德州扑克".into(),
            name_en: "Texas Hold'em".into(),
            min_players: 2,
            max_players: 9,
            default_players: 6,
            teams: false,
        }
    }

    fn setup(opts: &Options, players: usize, rng: &mut Rng) -> Result<State, RuleError> {
        if !(2..=9).contains(&players) {
            return Err(RuleError::BadInput("德州扑克 needs 2–9 players".into()));
        }
        if opts.big_blind <= 0 || opts.small_blind <= 0 || opts.starting_stack <= opts.big_blind {
            return Err(RuleError::BadInput("invalid blinds / stack".into()));
        }
        let player = Player {
            stack: opts.starting_stack,
            bet: 0,
            committed: 0,
            folded: false,
            all_in: false,
            busted: false,
            hole: Vec::new(),
            stats: PlayerStats::default(),
            vpip_hand: false,
            pfr_hand: false,
        };
        let mut state = State {
            opts: opts.clone(),
            players: vec![player; players],
            button: rand::Rng::gen_range(rng, 0..players) as Seat,
            deck: Vec::new(),
            board: Vec::new(),
            street: Street::Preflop,
            turn: None,
            current_bet: 0,
            min_raise: opts.big_blind,
            pending: vec![false; players],
            raise_closed: vec![false; players],
            hand_no: 0,
            blinds: (opts.small_blind, opts.big_blind),
            phase: Phase::Betting,
            log: Vec::new(),
            last_result: None,
            start_stacks: vec![opts.starting_stack; players],
        };
        start_hand(&mut state, rng);
        Ok(state)
    }

    fn to_act(state: &State) -> Vec<Seat> {
        match &state.phase {
            Phase::Betting => state.turn.into_iter().collect(),
            Phase::HandOver { ready } => (0..ready.len() as Seat).filter(|&s| !ready[s as usize]).collect(),
            Phase::MatchOver => vec![],
        }
    }

    fn view(state: &State, viewer: Option<Seat>) -> View {
        let shown = state.last_result.as_ref().filter(|_| state.phase != Phase::Betting).map(|r| &r.shown);
        let players = state
            .players
            .iter()
            .enumerate()
            .map(|(s, p)| {
                let mut p = p.clone();
                let revealed = shown.is_some_and(|sh| sh[s].is_some());
                if viewer != Some(s as Seat) && !revealed {
                    p.hole.clear();
                }
                p
            })
            .collect();
        View {
            me: viewer,
            opts: state.opts.clone(),
            players,
            button: state.button,
            board: state.board.clone(),
            street: state.street,
            turn: state.turn,
            pot: state.players.iter().map(|p| p.committed).sum(),
            current_bet: state.current_bet,
            min_raise: state.min_raise,
            hand_no: state.hand_no,
            blinds: state.blinds,
            phase: state.phase.clone(),
            log: state.log.clone(),
            last_result: state.last_result.clone(),
            legal: viewer.and_then(|s| state.legal(s)),
        }
    }

    fn apply(state: &mut State, seat: Seat, action: &Action, rng: &mut Rng) -> Result<Vec<Event>, RuleError> {
        if let (Phase::HandOver { ready }, Action::Next) = (&mut state.phase, action) {
            ready[seat as usize] = true;
            if ready.iter().all(|&r| r) {
                return Ok(start_hand(state, rng));
            }
            return Ok(vec![]);
        }
        let legal = state.legal(seat).ok_or(RuleError::NotYourTurn)?;
        let p = &state.players[seat as usize];
        // "All-in" means: put every chip in. When raising is not allowed
        // (short stack, reopened action closed, nobody left to face it) that is
        // a call — or a check when there is nothing to call.
        let action = match *action {
            Action::AllIn if legal.min_raise_to.is_none() || p.bet + p.stack <= state.current_bet => {
                if legal.to_call == 0 {
                    Action::Check
                } else {
                    Action::Call
                }
            }
            Action::AllIn => Action::Raise { to: p.bet + p.stack },
            ref a => a.clone(),
        };
        let preflop = state.street == Street::Preflop;
        match action {
            Action::Fold => {
                state.players[seat as usize].folded = true;
            }
            Action::Check => {
                if !legal.can_check {
                    return Err(illegal("cannot check facing a bet"));
                }
                state.players[seat as usize].stats.passive += u32::from(!preflop);
            }
            Action::Call => {
                if legal.to_call == 0 {
                    return Err(illegal("nothing to call"));
                }
                state.put(seat, legal.to_call);
                let p = &mut state.players[seat as usize];
                if preflop && !p.vpip_hand {
                    p.vpip_hand = true;
                    p.stats.vpip += 1;
                }
                p.stats.passive += u32::from(!preflop);
            }
            Action::Raise { to } => {
                let min_to = legal.min_raise_to.ok_or_else(|| illegal("cannot raise"))?;
                if to > legal.max_raise_to || (to < min_to && to != legal.max_raise_to) || to <= state.current_bet {
                    return Err(illegal(format!("raise must be between {min_to} and {}", legal.max_raise_to)));
                }
                let bet = state.players[seat as usize].bet;
                state.put(seat, to - bet);
                let increment = to - state.current_bet;
                let full = increment >= state.min_raise;
                if full {
                    state.min_raise = increment;
                }
                state.current_bet = to;
                let n = state.players.len();
                state.raise_closed.resize(n, false);
                for (i, o) in state.players.iter().enumerate() {
                    if i == seat as usize {
                        continue;
                    }
                    if full {
                        state.raise_closed[i] = false;
                    } else if !state.pending[i] {
                        // Already acted: a short all-in does not reopen the betting.
                        state.raise_closed[i] = true;
                    }
                    state.pending[i] = o.can_act();
                }
                let p = &mut state.players[seat as usize];
                if preflop {
                    if !p.vpip_hand {
                        p.vpip_hand = true;
                        p.stats.vpip += 1;
                    }
                    if !p.pfr_hand {
                        p.pfr_hand = true;
                        p.stats.pfr += 1;
                    }
                } else {
                    p.stats.aggressive += 1;
                }
            }
            Action::AllIn | Action::Next => return Err(illegal("not allowed now")),
        }
        state.pending[seat as usize] = false;
        let entry = LogEntry { seat, street: state.street, action, amount: state.players[seat as usize].bet };
        state.log.push(entry.clone());
        let mut events = vec![Event::Acted { entry }];
        events.extend(after_action(state, seat));
        Ok(events)
    }

    fn outcome(state: &State) -> Option<Outcome> {
        if state.phase != Phase::MatchOver {
            return None;
        }
        let mut ranking: Vec<Seat> = (0..state.n() as Seat).collect();
        ranking.sort_by_key(|&s| std::cmp::Reverse(state.players[s as usize].stack));
        Some(Outcome {
            scores: state.players.iter().map(|p| p.stack - state.opts.starting_stack).collect(),
            ranking,
            summary: format!("共 {} 手", state.hand_no),
        })
    }

    fn hands(state: &State) -> Vec<Vec<Card>> {
        state.players.iter().map(|p| p.hole.clone()).collect()
    }

    fn bot(level: Level) -> Box<dyn Bot<Self>> {
        Box::new(bot::PokerBot::new(level))
    }

    fn llm_context(view: &View, seat: Seat) -> Option<LlmContext> {
        let legal = view.legal.as_ref()?;
        let mut options = vec![];
        if legal.can_check {
            options.push(LlmOption { label: "过牌 check".into(), action: json!(Action::Check) });
        } else {
            options.push(LlmOption { label: "弃牌 fold".into(), action: json!(Action::Fold) });
            options.push(LlmOption { label: format!("跟注 call {}", legal.to_call), action: json!(Action::Call) });
        }
        if let Some(min) = legal.min_raise_to {
            let pot = view.pot + legal.to_call;
            let mut sizes = vec![min];
            for frac in [0.5, 0.75, 1.0] {
                let to = view.current_bet + (pot as f64 * frac) as Chips;
                if to > min && to < legal.max_raise_to {
                    sizes.push(to);
                }
            }
            sizes.dedup();
            for to in sizes {
                options.push(LlmOption { label: format!("加注到 raise to {to}"), action: json!(Action::Raise { to }) });
            }
            options.push(LlmOption { label: format!("全下 all-in ({})", legal.max_raise_to), action: json!(Action::AllIn) });
        }
        let me = &view.players[seat as usize];
        let others: Vec<String> = view
            .players
            .iter()
            .enumerate()
            .filter(|(s, p)| *s != seat as usize && !p.busted)
            .map(|(s, p)| {
                format!(
                    "座位{s}: 筹码{} 本轮下注{}{} (VPIP {:.0}%, PFR {:.0}%)",
                    p.stack,
                    p.bet,
                    if p.folded { " 已弃牌" } else if p.all_in { " 全下" } else { "" },
                    p.stats.vpip_rate() * 100.0,
                    p.stats.pfr_rate() * 100.0
                )
            })
            .collect();
        let log: Vec<String> = view.log.iter().map(|e| format!("座位{} {:?} {:?} {}", e.seat, e.street, e.action, e.amount)).collect();
        Some(LlmContext {
            rules: "无限注德州扑克。两张底牌+五张公共牌取最佳五张。".into(),
            situation: format!(
                "你是座位{seat}，庄家位座位{}。盲注 {}/{}。\n你的底牌: {} 公共牌: {}\n你的筹码 {}，本轮已下注 {}，底池 {}，需跟注 {}。\n其他玩家:\n{}\n本手行动记录:\n{}",
                view.button,
                view.blinds.0,
                view.blinds.1,
                me.hole.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" "),
                view.board.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" "),
                me.stack,
                me.bet,
                view.pot,
                legal.to_call,
                others.join("\n"),
                log.join("\n"),
            ),
            options,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::{cards, rng_from_seed};

    #[test]
    fn bots_play_tournaments_to_the_end() {
        for seed in 0..6u64 {
            let mut rng = rng_from_seed(seed);
            let players = 2 + seed as usize;
            let opts = Options { blind_up_every: 5, ..Options::default() };
            let mut state = Holdem::setup(&opts, players, &mut rng).unwrap();
            let total = opts.starting_stack * players as Chips;
            let mut steps = 0;
            while Holdem::outcome(&state).is_none() {
                for seat in Holdem::to_act(&state) {
                    let view = Holdem::view(&state, Some(seat));
                    let level = [Level::Easy, Level::Normal, Level::Hard, Level::Master][seat as usize % 4];
                    let action = Holdem::bot(level).decide(&view, seat, &mut rng);
                    Holdem::apply(&mut state, seat, &action, &mut rng)
                        .unwrap_or_else(|e| panic!("seed {seed}: {action:?}: {e}"));
                }
                let chips: Chips = state.players.iter().map(|p| p.stack + p.committed).sum();
                if state.phase == Phase::Betting {
                    assert_eq!(chips, total, "chips conserved mid-hand");
                }
                steps += 1;
                assert!(steps < 50_000);
            }
            let stacks: Chips = state.players.iter().map(|p| p.stack).sum();
            assert_eq!(stacks, total);
        }
    }

    #[test]
    fn side_pots() {
        let mut rng = rng_from_seed(5);
        let mut state = Holdem::setup(&Options { mode: Mode::Cash, ..Options::default() }, 3, &mut rng).unwrap();
        // Rig: seat 0 short stack with the best hand, seat 1 second best, seat 2 worst.
        for (s, (stack, hole)) in [(100, "AS AD"), (1000, "KS KD"), (1000, "2C 7D")].into_iter().enumerate() {
            let p = &mut state.players[s];
            p.stack = stack;
            p.committed = 0;
            p.bet = 0;
            p.hole = cards(hole);
        }
        state.board = cards("AH KH 3C 8S 9D");
        state.deck.retain(|c| !state.board.contains(c));
        for s in 0..3 {
            let p = &mut state.players[s];
            let amt = if s == 0 { 100 } else { 500 };
            p.stack -= amt;
            p.committed = amt;
        }
        let evs = finish_hand(&mut state);
        let Event::HandOver { result } = &evs[0] else { panic!() };
        assert_eq!(result.pots[0], PotResult { amount: 300, winners: vec![0], hand_name: Some("三条".into()) });
        assert_eq!(result.pots[1].amount, 800);
        assert_eq!(result.pots[1].winners, vec![1]);
        assert_eq!(state.players[0].stack, 300);
        assert_eq!(state.players[1].stack, 500 + 800);
    }

    #[test]
    fn short_all_in_does_not_reopen_raising() {
        let mut rng = rng_from_seed(11);
        let opts = Options { mode: Mode::Cash, ..Options::default() };
        let mut state = Holdem::setup(&opts, 3, &mut rng).unwrap();
        // Play until preflop action starts; find the three seats in order.
        let first = state.turn.unwrap();
        let second = (first + 1) % 3;
        let third = (first + 2) % 3;
        // `third` is short: only slightly more than a min-raise call.
        state.players[third as usize].stack = state.players[third as usize].stack.min(70 - state.players[third as usize].bet);
        Holdem::apply(&mut state, first, &Action::Raise { to: 60 }, &mut rng).unwrap();
        Holdem::apply(&mut state, second, &Action::Call, &mut rng).unwrap();
        // Short all-in to 70 (increment 10 < min raise 40).
        Holdem::apply(&mut state, third, &Action::AllIn, &mut rng).unwrap();
        assert_eq!(state.current_bet, 70);
        let legal = state.legal(state.turn.unwrap()).unwrap();
        assert_eq!(legal.to_call, 10);
        assert!(legal.min_raise_to.is_none(), "first raiser already acted: may only call or fold");
        assert!(Holdem::apply(&mut state, first, &Action::Raise { to: 200 }, &mut rng).is_err());
    }

    #[test]
    fn hidden_hole_cards() {
        let mut rng = rng_from_seed(2);
        let state = Holdem::setup(&Options::default(), 4, &mut rng).unwrap();
        let v = Holdem::view(&state, Some(1));
        assert_eq!(v.players[1].hole.len(), 2);
        assert!(v.players.iter().enumerate().all(|(s, p)| s == 1 || p.hole.is_empty()));
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;
    use pc_core::rng_from_seed;
    use rand::Rng as _;

    /// Pick a uniformly random legal action (including odd raise sizes).
    pub(crate) fn random_action(view: &View, rng: &mut Rng) -> Action {
        if view.phase != Phase::Betting {
            return Action::Next;
        }
        let Some(l) = &view.legal else { return Action::Next };
        let mut options = vec![Action::Fold, Action::AllIn];
        options.push(if l.can_check { Action::Check } else { Action::Call });
        if let Some(min) = l.min_raise_to {
            options.push(Action::Raise { to: min });
            options.push(Action::Raise { to: l.max_raise_to });
            if l.max_raise_to > min {
                options.push(Action::Raise { to: rng.gen_range(min..=l.max_raise_to) });
            }
        }
        options[rng.gen_range(0..options.len())].clone()
    }

    #[test]
    fn random_play_never_panics_and_conserves_chips() {
        for seed in 0..400u64 {
            let mut rng = rng_from_seed(seed);
            let players = 2 + (seed as usize % 8);
            let opts = Options {
                mode: if seed % 2 == 0 { Mode::Cash } else { Mode::Tournament },
                starting_stack: [100, 333, 2000][seed as usize % 3],
                small_blind: 5 + (seed as i64 % 3) * 5,
                big_blind: 20 + (seed as i64 % 3) * 10,
                ante: [0, 0, 3][seed as usize % 3],
                max_hands: 40,
                blind_up_every: 3,
            };
            let total = opts.starting_stack * players as Chips;
            let mut state = Holdem::setup(&opts, players, &mut rng).unwrap();
            let mut steps = 0;
            while Holdem::outcome(&state).is_none() {
                for seat in Holdem::to_act(&state) {
                    let view = Holdem::view(&state, Some(seat));
                    let action = random_action(&view, &mut rng);
                    Holdem::apply(&mut state, seat, &action, &mut rng)
                        .unwrap_or_else(|e| panic!("seed {seed}: legal action {action:?} rejected: {e}"));
                }
                let chips: Chips = state.players.iter().map(|p| p.stack + p.committed).sum();
                if state.phase == Phase::Betting {
                    assert_eq!(chips, total, "seed {seed}: chips conserved");
                }
                assert!(state.players.iter().all(|p| p.stack >= 0), "seed {seed}: negative stack");
                steps += 1;
                assert!(steps < 20_000, "seed {seed}: no progress");
            }
        }
    }
}
