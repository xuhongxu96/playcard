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
    /// The five cards each shown hand plays (hole + board).
    #[serde(default)]
    pub best: Vec<Option<Vec<Card>>>,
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
        best: (0..n)
            .map(|s| {
                let p = &state.players[s];
                (showdown && contenders.contains(&(s as Seat))).then(|| {
                    let mut seven = p.hole.clone();
                    seven.extend_from_slice(&state.board);
                    eval::best_five(&seven)
                })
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
        // A small blind above the big blind would leave the small blind "owing"
        // a negative call, which minted chips.
        if opts.big_blind <= 0 || opts.small_blind <= 0 || opts.small_blind > opts.big_blind || opts.starting_stack <= opts.big_blind {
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
            *ready.get_mut(seat as usize).ok_or(RuleError::NotYourTurn)? = true;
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
        // `legal` belongs to the viewer; another seat's context can't be built from it.
        let legal = view.legal.as_ref().filter(|_| view.me == Some(seat))?;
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

#[cfg(test)]
mod fuzz_probe {
    use super::fuzz::random_action;
    use super::*;
    use pc_core::rng_from_seed;

    /// Bots and LLM options on any seat's view never panic; for the actor they are legal.
    fn probe(state: &State, seat: Seat, step: usize, rng: &mut Rng) {
        let view = Holdem::view(state, Some(seat));
        let acting = Holdem::to_act(state).contains(&seat);
        if let Some(ctx) = Holdem::llm_context(&view, seat) {
            assert!(acting && state.phase == Phase::Betting);
            for o in &ctx.options {
                let a: Action = serde_json::from_value(o.action.clone()).unwrap();
                Holdem::apply(&mut state.clone(), seat, &a, rng).unwrap_or_else(|e| panic!("llm option {}: {e}", o.label));
            }
        }
        // Another seat's context / decision from this view: nothing, not a panic.
        let other = (seat + 1) % state.players.len() as Seat;
        assert!(Holdem::llm_context(&view, other).is_none());
        assert_eq!(Holdem::bot(Level::Easy).decide(&view, other, rng), Action::Next);
        let mut levels = vec![Level::Easy, Level::Normal];
        if step.is_multiple_of(30) {
            levels.push(Level::Hard);
        }
        if step.is_multiple_of(150) {
            levels.push(Level::Master);
        }
        for level in levels {
            let a = Holdem::bot(level).decide(&view, seat, rng);
            if acting {
                Holdem::apply(&mut state.clone(), seat, &a, rng).unwrap_or_else(|e| panic!("{level:?} bot {a:?}: {e}"));
            }
        }
    }

    fn check_views(state: &State) {
        let shown = state.last_result.as_ref().filter(|_| state.phase != Phase::Betting).map(|r| r.shown.clone());
        for viewer in (0..state.players.len() as Seat).map(Some).chain([None]) {
            let v = Holdem::view(state, viewer);
            assert_eq!(v.pot, state.players.iter().map(|p| p.committed).sum::<Chips>());
            assert_eq!(v.pot(), v.pot);
            for (s, p) in v.players.iter().enumerate() {
                let revealed = shown.as_ref().is_some_and(|sh| sh[s].is_some());
                if viewer == Some(s as Seat) || revealed {
                    assert_eq!(p.hole, state.players[s].hole);
                } else {
                    assert!(p.hole.is_empty(), "seat {s}'s hole cards leak to {viewer:?}");
                }
            }
            match viewer {
                Some(s) => assert_eq!(v.legal, state.legal(s)),
                None => assert!(v.legal.is_none()),
            }
        }
    }

    #[test]
    fn random_play_with_probes() {
        for seed in 0..40u64 {
            let mut rng = rng_from_seed(1000 + seed);
            let players = 2 + (seed as usize % 8);
            let big = [2, 20, 50][seed as usize % 3];
            let opts = Options {
                mode: if seed % 3 == 0 { Mode::Cash } else { Mode::Tournament },
                starting_stack: [big + 1, 150, 1000][seed as usize % 3],
                small_blind: (big / 2).max(1),
                big_blind: big,
                // Antes up to (and beyond) a whole stack.
                ante: [0, 5, 400][(seed / 3) as usize % 3],
                max_hands: 15,
                blind_up_every: [0, 1, 4][seed as usize % 3],
            };
            let total = opts.starting_stack * players as Chips;
            let mut state = Holdem::setup(&opts, players, &mut rng).unwrap();
            let mut steps = 0;
            while Holdem::outcome(&state).is_none() {
                if steps % 4 == 0 {
                    check_views(&state);
                }
                let actors = Holdem::to_act(&state);
                assert!(!actors.is_empty(), "seed {seed}: stuck in {:?}", state.phase);
                for seat in actors {
                    if steps % 5 == 0 {
                        probe(&state, seat, steps, &mut rng);
                    }
                    let view = Holdem::view(&state, Some(seat));
                    if state.phase == Phase::Betting {
                        let before = serde_json::to_value(&state).unwrap();
                        let other = (seat + 1) % players as Seat;
                        assert_eq!(Holdem::apply(&mut state, other, &Action::Fold, &mut rng).unwrap_err(), RuleError::NotYourTurn);
                        assert!(Holdem::apply(&mut state, seat, &Action::Next, &mut rng).is_err());
                        let l = state.legal(seat).unwrap();
                        assert!(Holdem::apply(&mut state, seat, &Action::Raise { to: l.max_raise_to + 1 }, &mut rng).is_err());
                        if l.can_check {
                            assert!(Holdem::apply(&mut state, seat, &Action::Call, &mut rng).is_err());
                        } else {
                            assert!(Holdem::apply(&mut state, seat, &Action::Check, &mut rng).is_err());
                        }
                        assert_eq!(serde_json::to_value(&state).unwrap(), before, "rejected actions leave no trace");
                    } else {
                        assert_eq!(Holdem::apply(&mut state, 200, &Action::Next, &mut rng).unwrap_err(), RuleError::NotYourTurn);
                    }
                    let action = random_action(&view, &mut rng);
                    Holdem::apply(&mut state, seat, &action, &mut rng)
                        .unwrap_or_else(|e| panic!("seed {seed}: legal action {action:?} rejected: {e}"));
                }
                let chips: Chips = state.players.iter().map(|p| p.stack + p.committed).sum();
                if state.phase == Phase::Betting {
                    assert_eq!(chips, total, "seed {seed}: chips conserved");
                    let l = state.turn.and_then(|t| state.legal(t));
                    if let Some(l) = l {
                        assert!(l.to_call >= 0 && l.max_raise_to >= l.to_call);
                        assert!(l.min_raise_to.is_none_or(|m| m <= l.max_raise_to && m > state.current_bet));
                    }
                } else {
                    let stacks: Chips = state.players.iter().map(|p| p.stack).sum();
                    assert_eq!(stacks, total, "seed {seed}: pots fully paid out");
                    let r = state.last_result.as_ref().unwrap();
                    assert_eq!(r.net.iter().sum::<Chips>(), 0);
                    if r.shown.iter().any(Option::is_some) {
                        assert_eq!(r.board.len(), 5, "showdowns use a full board");
                    }
                }
                steps += 1;
                assert!(steps < 20_000, "seed {seed}: no progress");
            }
            let out = Holdem::outcome(&state).unwrap();
            assert_eq!(out.scores.iter().sum::<Chips>(), 0);
            if opts.mode == Mode::Cash {
                assert!(state.hand_no <= opts.max_hands);
            }
        }
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;
    use pc_core::{cards, rng_from_seed};

    fn cash(players: usize, seed: u64) -> (State, Rng) {
        let mut rng = rng_from_seed(seed);
        let s = Holdem::setup(&Options { mode: Mode::Cash, ..Options::default() }, players, &mut rng).unwrap();
        (s, rng)
    }

    #[test]
    fn setup_validation_and_meta() {
        let mut rng = rng_from_seed(0);
        let d = Options::default();
        for p in [0, 1, 10] {
            assert!(matches!(Holdem::setup(&d, p, &mut rng), Err(RuleError::BadInput(_))));
        }
        for o in [
            Options { big_blind: 0, ..d.clone() },
            Options { small_blind: 0, ..d.clone() },
            Options { small_blind: -5, ..d.clone() },
            Options { small_blind: 50, big_blind: 20, ..d.clone() },
            Options { starting_stack: 20, ..d.clone() },
        ] {
            assert!(matches!(Holdem::setup(&o, 4, &mut rng), Err(RuleError::BadInput(_))), "{o:?}");
        }
        assert!(Holdem::setup(&Options { small_blind: 20, big_blind: 20, ..d }, 4, &mut rng).is_ok());
        let m = Holdem::meta();
        assert_eq!((m.id.as_str(), m.min_players, m.max_players), ("texas-holdem", 2, 9));
        let stats = PlayerStats::default();
        assert_eq!((stats.vpip_rate(), stats.pfr_rate(), stats.aggression()), (0.5, 0.2, 1.0));
        let stats = PlayerStats { hands: 10, vpip: 5, pfr: 2, aggressive: 3, passive: 1 };
        assert_eq!((stats.vpip_rate(), stats.pfr_rate(), stats.aggression()), (0.5, 0.2, 2.0));
    }

    #[test]
    fn blinds_and_turn_order() {
        // Heads-up: the button posts the small blind and acts first preflop.
        let (state, _) = cash(2, 3);
        let b = state.button as usize;
        assert_eq!(state.players[b].bet, 10);
        assert_eq!(state.players[1 - b].bet, 20);
        assert_eq!(state.turn, Some(state.button));
        // Three handed: SB left of the button, BB next, UTG = the button acts first.
        let (state, _) = cash(3, 4);
        let b = state.button;
        assert_eq!(state.players[((b + 1) % 3) as usize].bet, 10);
        assert_eq!(state.players[((b + 2) % 3) as usize].bet, 20);
        assert_eq!(state.turn, Some(b));
        let l = state.legal(b).unwrap();
        assert_eq!(l, Legal { can_check: false, to_call: 20, min_raise_to: Some(40), max_raise_to: 2000 });
        assert!(state.legal((b + 1) % 3).is_none(), "not their turn");
        let ev = Holdem::view(&state, Some(b));
        assert_eq!(ev.legal, Some(l));
        assert_eq!(Holdem::hands(&state).iter().filter(|h| h.len() == 2).count(), 3);
    }

    #[test]
    fn antes_go_to_the_pot_but_not_the_bet() {
        let mut rng = rng_from_seed(5);
        let opts = Options { mode: Mode::Cash, ante: 5, ..Options::default() };
        let state = Holdem::setup(&opts, 4, &mut rng).unwrap();
        assert_eq!(Holdem::view(&state, None).pot, 4 * 5 + 10 + 20);
        assert_eq!(state.players.iter().map(|p| p.bet).sum::<Chips>(), 30);
        // An ante bigger than every stack: everyone is all-in, the board runs out.
        let opts = Options { mode: Mode::Cash, ante: 5000, ..Options::default() };
        let state = Holdem::setup(&opts, 3, &mut rng).unwrap();
        assert!(matches!(state.phase, Phase::HandOver { .. } | Phase::MatchOver));
        assert_eq!(state.board.len(), 5);
        assert_eq!(state.players.iter().map(|p| p.stack).sum::<Chips>(), 6000);
    }

    #[test]
    fn tournament_blind_steps() {
        let mut rng = rng_from_seed(6);
        let opts = Options { blind_up_every: 2, starting_stack: 1_000_000, ..Options::default() };
        let mut state = Holdem::setup(&opts, 2, &mut rng).unwrap();
        let mut seen = vec![state.blinds];
        for _ in 0..30 {
            // Fold every hand quickly, then everyone presses Next.
            while let Some(t) = state.turn {
                Holdem::apply(&mut state, t, &Action::Fold, &mut rng).unwrap();
            }
            for s in Holdem::to_act(&state) {
                Holdem::apply(&mut state, s, &Action::Next, &mut rng).unwrap();
            }
            seen.push(state.blinds);
        }
        assert_eq!(seen[0], (10, 20));
        assert_eq!(seen[1], (10, 20));
        assert_eq!(seen[2], (15, 30));
        assert_eq!(seen[4], (25, 50));
        assert_eq!(seen[6], (50, 100));
        assert_eq!(*seen.last().unwrap(), (1000, 2000), "capped at the last step");
        // blind_up_every = 0 behaves like 1.
        let opts = Options { blind_up_every: 0, ..Options::default() };
        let mut state = Holdem::setup(&opts, 2, &mut rng).unwrap();
        while let Some(t) = state.turn {
            Holdem::apply(&mut state, t, &Action::Fold, &mut rng).unwrap();
        }
        for s in Holdem::to_act(&state) {
            Holdem::apply(&mut state, s, &Action::Next, &mut rng).unwrap();
        }
        assert_eq!(state.blinds, (15, 30));
    }

    #[test]
    fn cash_game_ends_after_max_hands() {
        let mut rng = rng_from_seed(7);
        let opts = Options { mode: Mode::Cash, max_hands: 3, ..Options::default() };
        let mut state = Holdem::setup(&opts, 3, &mut rng).unwrap();
        while Holdem::outcome(&state).is_none() {
            for s in Holdem::to_act(&state) {
                let a = if state.phase == Phase::Betting { Action::Fold } else { Action::Next };
                Holdem::apply(&mut state, s, &a, &mut rng).unwrap();
            }
        }
        assert_eq!(state.hand_no, 3);
        assert!(Holdem::to_act(&state).is_empty());
        let out = Holdem::outcome(&state).unwrap();
        assert_eq!(out.scores.iter().sum::<Chips>(), 0);
        assert!(out.summary.contains('3'));
        assert!(Holdem::apply(&mut state, 0, &Action::Next, &mut rng).is_err());
        let v = Holdem::view(&state, Some(0));
        assert_eq!(Holdem::bot(Level::Normal).decide(&v, 0, &mut rng), Action::Next);
        assert!(Holdem::llm_context(&v, 0).is_none());
    }

    #[test]
    fn hand_over_reveals_only_showdown_hands_and_next_is_per_seat() {
        let (mut state, mut rng) = cash(3, 8);
        // Everyone checks/calls down: a showdown between all three.
        while let Some(t) = state.turn {
            let l = state.legal(t).unwrap();
            let a = if l.can_check { Action::Check } else { Action::Call };
            Holdem::apply(&mut state, t, &a, &mut rng).unwrap();
        }
        let Phase::HandOver { .. } = state.phase else { panic!("{:?}", state.phase) };
        let r = state.last_result.clone().unwrap();
        assert!(r.shown.iter().all(Option::is_some));
        assert!(r.pots.iter().all(|p| p.hand_name.is_some()));
        let v = Holdem::view(&state, None);
        assert!(v.players.iter().all(|p| p.hole.len() == 2), "showdown hands are public");
        assert_eq!(Holdem::to_act(&state), vec![0, 1, 2]);
        assert_eq!(Holdem::apply(&mut state, 3, &Action::Next, &mut rng).unwrap_err(), RuleError::NotYourTurn);
        assert!(Holdem::apply(&mut state, 0, &Action::Fold, &mut rng).is_err());
        assert!(Holdem::apply(&mut state, 0, &Action::Next, &mut rng).unwrap().is_empty());
        assert_eq!(Holdem::to_act(&state), vec![1, 2]);
        Holdem::apply(&mut state, 1, &Action::Next, &mut rng).unwrap();
        let evs = Holdem::apply(&mut state, 2, &Action::Next, &mut rng).unwrap();
        assert!(matches!(evs[0], Event::HandStart { hand_no: 2, .. }));
        // New hand: last hand's shown cards are hidden again.
        let v = Holdem::view(&state, None);
        assert!(v.players.iter().all(|p| p.hole.is_empty()));
    }

    #[test]
    fn fold_win_shows_nothing() {
        let (mut state, mut rng) = cash(3, 9);
        let first = state.turn.unwrap();
        Holdem::apply(&mut state, first, &Action::Fold, &mut rng).unwrap();
        let second = state.turn.unwrap();
        let evs = Holdem::apply(&mut state, second, &Action::Fold, &mut rng).unwrap();
        assert!(evs.iter().any(|e| matches!(e, Event::HandOver { .. })));
        let r = state.last_result.clone().unwrap();
        assert!(r.shown.iter().all(Option::is_none));
        assert!(r.board.is_empty());
        assert_eq!(r.pots.len(), 1);
        assert_eq!(r.pots[0].amount, 30);
        assert_eq!(r.pots[0].hand_name, None);
        assert_eq!(r.net.iter().sum::<Chips>(), 0);
    }

    #[test]
    fn raise_validation() {
        let (mut state, mut rng) = cash(3, 10);
        let t = state.turn.unwrap();
        for to in [20, 25, 39, 2001, 0, -5] {
            assert!(matches!(Holdem::apply(&mut state, t, &Action::Raise { to }, &mut rng), Err(RuleError::Illegal(_))), "{to}");
        }
        assert!(Holdem::apply(&mut state, t, &Action::Check, &mut rng).is_err());
        Holdem::apply(&mut state, t, &Action::Raise { to: 100 }, &mut rng).unwrap();
        assert_eq!((state.current_bet, state.min_raise), (100, 80));
        let t2 = state.turn.unwrap();
        assert!(Holdem::apply(&mut state, t2, &Action::Raise { to: 150 }, &mut rng).is_err(), "below a full re-raise");
        Holdem::apply(&mut state, t2, &Action::Raise { to: 180 }, &mut rng).unwrap();
        // A short stack may go all-in below a full raise.
        let t3 = state.turn.unwrap();
        state.players[t3 as usize].stack = 190 - state.players[t3 as usize].bet;
        let l = state.legal(t3).unwrap();
        assert_eq!(l.max_raise_to, 190);
        assert_eq!(l.min_raise_to, Some(190));
        Holdem::apply(&mut state, t3, &Action::Raise { to: 190 }, &mut rng).unwrap();
        assert_eq!(state.min_raise, 80, "an incomplete raise does not change the min raise");
        // Stats: preflop raises count as VPIP + PFR.
        assert_eq!(state.players[t as usize].stats.pfr, 1);
        assert_eq!(state.players[t as usize].stats.vpip, 1);
    }

    #[test]
    fn all_in_maps_to_call_or_check_when_raising_is_closed() {
        let (mut state, mut rng) = cash(2, 11);
        let sb = state.turn.unwrap();
        let bb = 1 - sb;
        // The big blind can't cover more than the call: AllIn is a call.
        state.players[bb as usize].stack = 5;
        let total: Chips = state.players.iter().map(|p| p.stack + p.committed).sum();
        Holdem::apply(&mut state, sb, &Action::Raise { to: 100 }, &mut rng).unwrap();
        let evs = Holdem::apply(&mut state, bb, &Action::AllIn, &mut rng).unwrap();
        assert!(matches!(&evs[0], Event::Acted { entry } if entry.action == Action::Call));
        assert!(state.players[bb as usize].all_in);
        // Nobody can act any more: the board runs out to showdown.
        assert_eq!(state.board.len(), 5);
        assert_eq!(state.players.iter().map(|p| p.stack).sum::<Chips>(), total);

        // AllIn with nothing to call and nobody left to raise against is a check.
        let (mut state, mut rng) = cash(2, 12);
        let sb = state.turn.unwrap();
        let bb = 1 - sb;
        state.players[sb as usize].stack = 10; // SB calls all-in for the remaining 10
        Holdem::apply(&mut state, sb, &Action::Call, &mut rng).unwrap();
        assert!(state.players[sb as usize].all_in);
        let l = state.legal(bb).unwrap();
        assert!(l.can_check);
        assert!(l.min_raise_to.is_none(), "no one left to face a raise");
        let evs = Holdem::apply(&mut state, bb, &Action::AllIn, &mut rng).unwrap();
        assert!(matches!(&evs[0], Event::Acted { entry } if entry.action == Action::Check));
        assert!(Holdem::apply(&mut state.clone(), bb, &Action::Call, &mut rng).is_err());
    }

    #[test]
    fn side_pot_carry_and_odd_chips() {
        let (mut state, _) = cash(3, 13);
        // Seat 2 folded after putting in the most: its extra goes to the top pot's winner.
        state.board = cards("2C 7D 9H JS KD");
        for (s, (committed, hole, folded)) in [(100, "AS AD", false), (100, "QS QD", false), (300, "3C 4D", true)].into_iter().enumerate() {
            let p = &mut state.players[s];
            p.committed = committed;
            p.stack = 1000;
            p.hole = cards(hole);
            p.folded = folded;
            p.bet = 0;
        }
        state.start_stacks = vec![1100, 1100, 1300];
        finish_hand(&mut state);
        let r = state.last_result.clone().unwrap();
        assert_eq!(r.pots.len(), 1);
        assert_eq!(r.pots[0].amount, 500);
        assert_eq!(state.players[0].stack, 1500);
        assert!(r.shown[2].is_none(), "folded hands are not shown");

        // A split pot with an odd chip: the first winner left of the button gets it.
        let (mut state, _) = cash(3, 14);
        state.button = 0;
        state.board = cards("AS KD QH JC TS");
        for s in 0..3 {
            let p = &mut state.players[s];
            p.committed = [51, 51, 1][s];
            p.stack = 0;
            p.hole = cards(["2C 3D", "2D 3C", "4H 5H"][s]);
            p.folded = s == 2;
        }
        state.start_stacks = vec![51, 51, 1];
        finish_hand(&mut state);
        let r = state.last_result.clone().unwrap();
        assert_eq!(r.pots.len(), 1, "same winners merge into one pot");
        assert_eq!(r.pots[0].amount, 103);
        assert_eq!(r.pots[0].winners, vec![1, 0]);
        assert_eq!((state.players[1].stack, state.players[0].stack), (52, 51));
        assert!(state.players[2].busted);
        assert_eq!(state.phase, Phase::HandOver { ready: vec![false, false, true] });
    }

    #[test]
    fn showdown_fills_the_board_and_last_player_standing_ends_tournament() {
        let (mut state, _) = cash(2, 15);
        state.opts.mode = Mode::Tournament;
        state.board.clear();
        for s in 0..2 {
            state.players[s].committed = 2000;
            state.players[s].stack = 0;
        }
        state.players[0].hole = cards("AS AD");
        state.players[1].hole = cards("2C 7D");
        state.deck = build_deck(1, false).into_iter().filter(|c| !cards("AS AD 2C 7D 2S 2H 7S 7H").contains(c)).collect();
        finish_hand(&mut state);
        assert_eq!(state.board.len(), 5);
        assert_eq!(state.street, Street::Showdown);
        assert_eq!(state.phase, Phase::MatchOver);
        let out = Holdem::outcome(&state).unwrap();
        assert_eq!(out.ranking[0], 0);
        assert_eq!(out.scores, vec![2000, -2000]);
    }

    #[test]
    fn settle_with_one_player_left_and_busted_button() {
        // advance_if_settled with a single player in the hand awards the pot.
        let (mut state, _) = cash(3, 16);
        state.turn = None;
        state.players[0].folded = true;
        state.players[1].folded = true;
        let evs = advance_if_settled(&mut state);
        assert!(matches!(evs[0], Event::HandOver { .. }));
        // The first hand skips a busted button.
        let (mut state, mut rng) = cash(3, 17);
        state.hand_no = 0;
        state.button = 1;
        state.players[1].stack = 0;
        start_hand(&mut state, &mut rng);
        assert_eq!(state.button, 2);
        assert!(state.players[1].busted && state.players[1].hole.is_empty());
    }

    #[test]
    fn llm_context_options() {
        let (state, mut rng) = cash(3, 18);
        let t = state.turn.unwrap();
        let v = Holdem::view(&state, Some(t));
        let ctx = Holdem::llm_context(&v, t).unwrap();
        let labels: Vec<&str> = ctx.options.iter().map(|o| o.label.as_str()).collect();
        assert!(labels[0].contains("fold") && labels[1].contains("call 20"));
        assert!(labels.iter().any(|l| l.contains("raise to 40")));
        assert!(labels.last().unwrap().contains("all-in"));
        assert!(ctx.situation.contains("盲注 10/20"));
        for o in &ctx.options {
            let a: Action = serde_json::from_value(o.action.clone()).unwrap();
            Holdem::apply(&mut state.clone(), t, &a, &mut rng).unwrap();
        }
        // Spectator / other seats: no context, no decision.
        assert!(Holdem::llm_context(&Holdem::view(&state, None), t).is_none());
        assert!(Holdem::llm_context(&v, 200).is_none());
        assert_eq!(Holdem::bot(Level::Hard).decide(&v, 200, &mut rng), Action::Next);
        assert_eq!(Holdem::bot(Level::Hard).decide(&Holdem::view(&state, None), t, &mut rng), Action::Next);
        // Big blind option: check is offered instead of fold/call.
        let (mut state, mut rng) = cash(2, 19);
        let sb = state.turn.unwrap();
        Holdem::apply(&mut state, sb, &Action::Call, &mut rng).unwrap();
        let bb = state.turn.unwrap();
        let mut v = Holdem::view(&state, Some(bb));
        v.players[sb as usize].folded = true; // describe a folded / all-in opponent
        let ctx = Holdem::llm_context(&v, bb).unwrap();
        assert!(ctx.options[0].label.contains("check"));
        assert!(ctx.situation.contains("已弃牌"));
        v.players[sb as usize].folded = false;
        v.players[sb as usize].all_in = true;
        assert!(Holdem::llm_context(&v, bb).unwrap().situation.contains("全下"));
    }

    #[test]
    fn bots_sometimes_bluff_raise_instead_of_folding() {
        // Heads-up on the flop, facing a pot-sized bet with nothing.
        let (mut state, _) = cash(2, 21);
        let sb = state.turn.unwrap();
        Holdem::apply(&mut state, sb, &Action::Call, &mut rng_from_seed(0)).unwrap();
        Holdem::apply(&mut state, 1 - sb, &Action::Check, &mut rng_from_seed(0)).unwrap();
        assert_eq!(state.street, Street::Flop);
        let first = state.turn.unwrap();
        Holdem::apply(&mut state, first, &Action::Raise { to: 400 }, &mut rng_from_seed(0)).unwrap();
        let me = state.turn.unwrap();
        state.players[me as usize].hole = cards("2C 7D");
        state.board = cards("AS KS QH");
        let v = Holdem::view(&state, Some(me));
        let (mut folds, mut raises) = (0, 0);
        for seed in 0..120 {
            match Holdem::bot(Level::Master).decide(&v, me, &mut rng_from_seed(seed)) {
                Action::Fold => folds += 1,
                Action::Raise { .. } | Action::AllIn => raises += 1,
                _ => {}
            }
        }
        assert!(folds > raises && raises > 0, "{folds} folds, {raises} bluffs");
    }

    #[test]
    fn equity_without_opponents_is_one() {
        let (state, mut rng) = cash(2, 20);
        let t = state.turn.unwrap();
        let mut v = Holdem::view(&state, Some(t));
        v.players[(1 - t) as usize].folded = true;
        assert_eq!(bot::PokerBot::new(Level::Normal).equity(&v, t, &mut rng), 1.0);
    }
}
