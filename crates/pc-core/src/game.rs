//! The [`Game`] trait every card game implements, and the type-erased
//! [`GamePlugin`] / [`GameSession`] forms the platform layers (rooms, network,
//! Tauri commands, WASM bindings) work with.
//!
//! Games are pure state machines: all randomness comes from the [`Rng`] the
//! caller passes in, so a seed plus the action log replays a match exactly.

use std::fmt::Debug;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

pub type Seat = u8;
pub type Rng = rand_chacha::ChaCha8Rng;

pub fn rng_from_seed(seed: u64) -> Rng {
    use rand::SeedableRng;
    Rng::seed_from_u64(seed)
}

/// Choose an index with the same RNG width on native and wasm32.
///
/// Sampling `usize` directly consumes 32 random bits on wasm32 and 64 bits on
/// 64-bit native targets. Replays therefore diverge even when they use the
/// same seed. `u64` preserves the existing 64-bit native sequence.
pub fn random_index(rng: &mut Rng, upper: usize) -> usize {
    assert!(upper > 0, "cannot sample an empty range");
    rand::Rng::gen_range(rng, 0u64..upper as u64) as usize
}

/// Fisher–Yates shuffle with stable RNG consumption across native and wasm32.
/// For card-sized slices this matches `rand 0.8`'s `SliceRandom::shuffle`.
pub fn shuffle<T>(values: &mut [T], rng: &mut Rng) {
    for i in (1..values.len()).rev() {
        let j = if i < u32::MAX as usize {
            rand::Rng::gen_range(rng, 0u32..=i as u32) as usize
        } else {
            random_index(rng, i + 1)
        };
        values.swap(i, j);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum RuleError {
    #[error("not your turn")]
    NotYourTurn,
    #[error("illegal action: {0}")]
    Illegal(String),
    #[error("bad input: {0}")]
    BadInput(String),
}

pub fn illegal(msg: impl Into<String>) -> RuleError {
    RuleError::Illegal(msg.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Easy,
    Normal,
    Hard,
    Master,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct GameMeta {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub min_players: u8,
    pub max_players: u8,
    pub default_players: u8,
    /// Seat `i` and `i + players/2` are partners.
    pub teams: bool,
}

/// Final (or per-round) result: one score delta per seat plus a summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub scores: Vec<i64>,
    /// Seats in finishing order (best first).
    pub ranking: Vec<Seat>,
    pub summary: String,
}

/// What a language-model player needs to choose a move: a rules primer, a
/// textual description of the situation, and the numbered legal options.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmContext {
    pub rules: String,
    pub situation: String,
    pub options: Vec<LlmOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmOption {
    pub label: String,
    pub action: Value,
}

pub trait Bot<G: Game + ?Sized>: Send {
    fn decide(&mut self, view: &G::View, seat: Seat, rng: &mut Rng) -> G::Action;
}

pub trait Game: 'static {
    type Options: Clone + Default + Send + Sync + Serialize + DeserializeOwned;
    type State: Clone + Send + Serialize + DeserializeOwned;
    type View: Clone + Send + Serialize + DeserializeOwned;
    type Action: Clone + Send + PartialEq + Debug + Serialize + DeserializeOwned;
    type Event: Clone + Send + Serialize;

    fn meta() -> GameMeta;
    fn setup(opts: &Self::Options, players: usize, rng: &mut Rng) -> Result<Self::State, RuleError>;
    /// Seats whose input the game is waiting for (several during e.g. tribute).
    fn to_act(state: &Self::State) -> Vec<Seat>;
    /// What `viewer` may see. `None` is a spectator (no hidden information).
    fn view(state: &Self::State, viewer: Option<Seat>) -> Self::View;
    fn apply(
        state: &mut Self::State,
        seat: Seat,
        action: &Self::Action,
        rng: &mut Rng,
    ) -> Result<Vec<Self::Event>, RuleError>;
    /// `Some` once the whole match is over.
    fn outcome(state: &Self::State) -> Option<Outcome>;

    fn bot(level: Level) -> Box<dyn Bot<Self>>;

    /// Game-specific client helpers (hints, selection matching, ...), computed
    /// from the requesting player's own view so clients never need the state.
    fn query(_view: &Self::View, _query: &Value) -> Result<Value, RuleError> {
        Err(RuleError::BadInput("no queries supported".into()))
    }

    /// Every player's private cards, for after-the-fact replays only.
    fn hands(_state: &Self::State) -> Vec<Vec<crate::Card>> {
        Vec::new()
    }

    fn llm_context(view: &Self::View, seat: Seat) -> Option<LlmContext> {
        let _ = (view, seat);
        None
    }
}

// ---------------------------------------------------------------------------
// Type erasure
// ---------------------------------------------------------------------------

pub trait GameSession: Send {
    fn game_id(&self) -> String;
    fn to_act(&self) -> Vec<Seat>;
    fn view(&self, viewer: Option<Seat>) -> Value;
    fn apply(&mut self, seat: Seat, action: &Value, rng: &mut Rng) -> Result<Vec<Value>, RuleError>;
    fn outcome(&self) -> Option<Outcome>;
    fn snapshot(&self) -> Value;
    /// All private cards (replays only; never sent during a live match).
    fn hands(&self) -> Vec<Vec<crate::Card>>;
}

pub trait GamePlugin: Send + Sync {
    fn meta(&self) -> GameMeta;
    fn default_options(&self) -> Value;
    fn new_session(&self, options: &Value, players: usize, rng: &mut Rng)
        -> Result<Box<dyn GameSession>, RuleError>;
    fn restore(&self, snapshot: &Value) -> Result<Box<dyn GameSession>, RuleError>;
    fn bot_decide(&self, view: &Value, seat: Seat, level: Level, rng: &mut Rng) -> Result<Value, RuleError>;
    fn query(&self, view: &Value, query: &Value) -> Result<Value, RuleError>;
    fn llm_context(&self, view: &Value, seat: Seat) -> Result<Option<LlmContext>, RuleError>;
}

fn from_json<T: DeserializeOwned>(v: &Value) -> Result<T, RuleError> {
    T::deserialize(v).map_err(|e| RuleError::BadInput(e.to_string()))
}

fn to_json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("game types serialize infallibly")
}

pub struct Session<G: Game> {
    pub state: G::State,
}

impl<G: Game> GameSession for Session<G> {
    fn game_id(&self) -> String {
        G::meta().id
    }
    fn to_act(&self) -> Vec<Seat> {
        G::to_act(&self.state)
    }
    fn view(&self, viewer: Option<Seat>) -> Value {
        to_json(&G::view(&self.state, viewer))
    }
    fn apply(&mut self, seat: Seat, action: &Value, rng: &mut Rng) -> Result<Vec<Value>, RuleError> {
        let action: G::Action = from_json(action)?;
        let events = G::apply(&mut self.state, seat, &action, rng)?;
        Ok(events.iter().map(to_json).collect())
    }
    fn outcome(&self) -> Option<Outcome> {
        G::outcome(&self.state)
    }
    fn snapshot(&self) -> Value {
        to_json(&self.state)
    }
    fn hands(&self) -> Vec<Vec<crate::Card>> {
        G::hands(&self.state)
    }
}

pub struct Plugin<G: Game>(std::marker::PhantomData<fn() -> G>);

impl<G: Game> Default for Plugin<G> {
    fn default() -> Self {
        Plugin(std::marker::PhantomData)
    }
}

impl<G: Game> GamePlugin for Plugin<G> {
    fn meta(&self) -> GameMeta {
        G::meta()
    }
    fn default_options(&self) -> Value {
        to_json(&G::Options::default())
    }
    fn new_session(
        &self,
        options: &Value,
        players: usize,
        rng: &mut Rng,
    ) -> Result<Box<dyn GameSession>, RuleError> {
        let opts: G::Options = if options.is_null() { G::Options::default() } else { from_json(options)? };
        Ok(Box::new(Session::<G> { state: G::setup(&opts, players, rng)? }))
    }
    fn restore(&self, snapshot: &Value) -> Result<Box<dyn GameSession>, RuleError> {
        Ok(Box::new(Session::<G> { state: from_json(snapshot)? }))
    }
    fn bot_decide(&self, view: &Value, seat: Seat, level: Level, rng: &mut Rng) -> Result<Value, RuleError> {
        let view: G::View = from_json(view)?;
        Ok(to_json(&G::bot(level).decide(&view, seat, rng)))
    }
    fn query(&self, view: &Value, query: &Value) -> Result<Value, RuleError> {
        G::query(&from_json(view)?, query)
    }
    fn llm_context(&self, view: &Value, seat: Seat) -> Result<Option<LlmContext>, RuleError> {
        Ok(G::llm_context(&from_json(view)?, seat))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cards, Card};

    /// A tiny game: each seat in turn adds 1..=3 to a counter; reaching the
    /// target wins. Seat 0's view hides seat 1's secret card.
    struct Race;

    #[derive(Clone, Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Opts {
        target: u32,
    }

    #[derive(Clone, Serialize, Deserialize)]
    struct St {
        target: u32,
        count: u32,
        turn: Seat,
        players: u8,
        winner: Option<Seat>,
        secrets: Vec<Card>,
    }

    #[derive(Clone, Serialize, Deserialize)]
    struct Vw {
        count: u32,
        turn: Seat,
        secret: Option<Card>,
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "type", rename_all = "camelCase")]
    enum Act {
        Add { n: u32 },
    }

    struct AddOne;
    impl Bot<Race> for AddOne {
        fn decide(&mut self, _: &Vw, _: Seat, _: &mut Rng) -> Act {
            Act::Add { n: 1 }
        }
    }

    impl Game for Race {
        type Options = Opts;
        type State = St;
        type View = Vw;
        type Action = Act;
        type Event = u32;

        fn meta() -> GameMeta {
            GameMeta {
                id: "race".into(),
                name_zh: "赛跑".into(),
                name_en: "Race".into(),
                min_players: 2,
                max_players: 2,
                default_players: 2,
                teams: false,
            }
        }
        fn setup(opts: &Opts, players: usize, _: &mut Rng) -> Result<St, RuleError> {
            if players != 2 {
                return Err(RuleError::BadInput("two players".into()));
            }
            let target = if opts.target == 0 { 5 } else { opts.target };
            Ok(St { target, count: 0, turn: 0, players: 2, winner: None, secrets: cards("AS KD") })
        }
        fn to_act(s: &St) -> Vec<Seat> {
            if s.winner.is_some() {
                vec![]
            } else {
                vec![s.turn]
            }
        }
        fn view(s: &St, viewer: Option<Seat>) -> Vw {
            Vw { count: s.count, turn: s.turn, secret: viewer.map(|v| s.secrets[v as usize]) }
        }
        fn apply(s: &mut St, seat: Seat, a: &Act, _: &mut Rng) -> Result<Vec<u32>, RuleError> {
            if s.winner.is_some() || seat != s.turn {
                return Err(RuleError::NotYourTurn);
            }
            let Act::Add { n } = *a;
            if !(1..=3).contains(&n) {
                return Err(illegal("add 1..=3"));
            }
            s.count += n;
            if s.count >= s.target {
                s.winner = Some(seat);
            }
            s.turn = (s.turn + 1) % s.players;
            Ok(vec![s.count])
        }
        fn outcome(s: &St) -> Option<Outcome> {
            let w = s.winner?;
            Some(Outcome {
                scores: (0..2).map(|p| if p == w { 1 } else { -1 }).collect(),
                ranking: vec![w, 1 - w],
                summary: "done".into(),
            })
        }
        fn bot(_: Level) -> Box<dyn Bot<Self>> {
            Box::new(AddOne)
        }
    }

    /// Uses the trait's default `query` / `hands` / `llm_context`.
    struct Bare;
    impl Game for Bare {
        type Options = Opts;
        type State = St;
        type View = Vw;
        type Action = Act;
        type Event = u32;
        fn meta() -> GameMeta {
            Race::meta()
        }
        fn setup(o: &Opts, p: usize, r: &mut Rng) -> Result<St, RuleError> {
            Race::setup(o, p, r)
        }
        fn to_act(s: &St) -> Vec<Seat> {
            Race::to_act(s)
        }
        fn view(s: &St, v: Option<Seat>) -> Vw {
            Race::view(s, v)
        }
        fn apply(s: &mut St, seat: Seat, a: &Act, r: &mut Rng) -> Result<Vec<u32>, RuleError> {
            Race::apply(s, seat, a, r)
        }
        fn outcome(s: &St) -> Option<Outcome> {
            Race::outcome(s)
        }
        fn bot(_: Level) -> Box<dyn Bot<Self>> {
            struct B;
            impl Bot<Bare> for B {
                fn decide(&mut self, _: &Vw, _: Seat, _: &mut Rng) -> Act {
                    Act::Add { n: 3 }
                }
            }
            Box::new(B)
        }
    }

    #[test]
    fn plugin_and_session_round_trip() {
        let plugin = Plugin::<Race>::default();
        let mut rng = rng_from_seed(1);
        assert_eq!(plugin.meta().id, "race");
        assert_eq!(plugin.default_options(), serde_json::json!({"target": 0}));
        // Null options → defaults; explicit options are honoured; bad ones are BadInput.
        let s = plugin.new_session(&Value::Null, 2, &mut rng).unwrap();
        assert_eq!(s.snapshot()["target"], 5);
        let mut s = plugin.new_session(&serde_json::json!({"target": 3}), 2, &mut rng).unwrap();
        assert_eq!(s.snapshot()["target"], 3);
        assert!(matches!(plugin.new_session(&serde_json::json!({"target": "x"}), 2, &mut rng), Err(RuleError::BadInput(_))));
        assert!(matches!(plugin.new_session(&serde_json::json!("opts"), 2, &mut rng), Err(RuleError::BadInput(_))));
        assert!(matches!(plugin.new_session(&Value::Null, 3, &mut rng), Err(RuleError::BadInput(_))), "setup errors pass through");
        assert_eq!(s.game_id(), "race");
        assert_eq!(s.to_act(), vec![0]);
        assert!(s.hands().is_empty(), "default hands()");
        // Views hide the other seat's secret.
        assert_eq!(s.view(Some(0))["secret"], "AS");
        assert_eq!(s.view(Some(1))["secret"], "KD");
        assert_eq!(s.view(None)["secret"], Value::Null);
        // Apply: bad JSON, wrong seat, illegal action, then a legal one.
        assert!(matches!(s.apply(0, &serde_json::json!({"type": "jump"}), &mut rng), Err(RuleError::BadInput(_))));
        assert!(matches!(s.apply(0, &Value::Null, &mut rng), Err(RuleError::BadInput(_))));
        assert_eq!(s.apply(1, &serde_json::json!({"type": "add", "n": 1}), &mut rng).unwrap_err(), RuleError::NotYourTurn);
        assert!(matches!(s.apply(0, &serde_json::json!({"type": "add", "n": 9}), &mut rng), Err(RuleError::Illegal(_))));
        assert_eq!(s.apply(0, &serde_json::json!({"type": "add", "n": 2}), &mut rng).unwrap(), vec![serde_json::json!(2)]);
        assert!(s.outcome().is_none());
        // Snapshot / restore continues the same match.
        let snap = s.snapshot();
        let mut r = plugin.restore(&snap).unwrap();
        assert_eq!(r.to_act(), vec![1]);
        assert!(matches!(plugin.restore(&serde_json::json!({"count": 1})), Err(RuleError::BadInput(_))));
        // Bots through the erased interface.
        let a = plugin.bot_decide(&r.view(Some(1)), 1, Level::Hard, &mut rng).unwrap();
        assert_eq!(a, serde_json::json!({"type": "add", "n": 1}));
        assert!(matches!(plugin.bot_decide(&serde_json::json!(5), 1, Level::Easy, &mut rng), Err(RuleError::BadInput(_))));
        r.apply(1, &a, &mut rng).unwrap();
        // Default query / llm_context.
        assert!(matches!(plugin.query(&r.view(Some(0)), &serde_json::json!({})), Err(RuleError::BadInput(_))));
        assert!(matches!(plugin.query(&serde_json::json!("nope"), &serde_json::json!({})), Err(RuleError::BadInput(_))));
        assert!(plugin.llm_context(&r.view(Some(0)), 0).unwrap().is_none());
        assert!(matches!(plugin.llm_context(&serde_json::json!(1), 0), Err(RuleError::BadInput(_))));
        let out = r.outcome().unwrap();
        assert_eq!(out.ranking, vec![1, 0], "the bot's +1 reached the target");
        assert_eq!(out.scores, vec![-1, 1]);
        assert!(r.to_act().is_empty());
        assert_eq!(r.apply(1, &a, &mut rng).unwrap_err(), RuleError::NotYourTurn);
    }

    #[test]
    fn default_trait_methods() {
        let mut rng = rng_from_seed(2);
        let st = Bare::setup(&Opts::default(), 2, &mut rng).unwrap();
        let v = Bare::view(&st, Some(0));
        assert!(Bare::query(&v, &Value::Null).is_err());
        assert!(Bare::hands(&st).is_empty());
        assert!(Bare::llm_context(&v, 0).is_none());
        assert_eq!(Bare::bot(Level::Master).decide(&v, 0, &mut rng), Act::Add { n: 3 });
        assert_eq!(Bare::meta().id, "race");
        assert_eq!(Bare::to_act(&st), vec![0]);
        let mut st2 = st.clone();
        assert_eq!(Bare::apply(&mut st2, 0, &Act::Add { n: 3 }, &mut rng).unwrap(), vec![3]);
        assert!(Bare::outcome(&st2).is_none());
        let p = Plugin::<Bare>::default();
        assert!(p.bot_decide(&serde_json::to_value(&v).unwrap(), 0, Level::Easy, &mut rng).is_ok());
    }

    #[test]
    fn errors_and_wire_formats() {
        assert_eq!(illegal("x"), RuleError::Illegal("x".into()));
        assert_eq!(RuleError::NotYourTurn.to_string(), "not your turn");
        assert_eq!(RuleError::BadInput("b".into()).to_string(), "bad input: b");
        assert_eq!(illegal("y").to_string(), "illegal action: y");
        assert_eq!(serde_json::to_value(RuleError::NotYourTurn).unwrap(), serde_json::json!({"kind": "notYourTurn"}));
        assert_eq!(
            serde_json::to_value(illegal("z")).unwrap(),
            serde_json::json!({"kind": "illegal", "message": "z"})
        );
        for l in [Level::Easy, Level::Normal, Level::Hard, Level::Master] {
            let v = serde_json::to_value(l).unwrap();
            assert_eq!(serde_json::from_value::<Level>(v).unwrap(), l);
        }
        assert_eq!(serde_json::to_value(Level::Master).unwrap(), "master");
        assert!(Level::Easy < Level::Master);
        // Same seed → same stream.
        use rand::Rng as _;
        let (mut a, mut b) = (rng_from_seed(9), rng_from_seed(9));
        assert_eq!(a.gen::<u64>(), b.gen::<u64>());
        let ctx = LlmContext { rules: "r".into(), situation: "s".into(), options: vec![LlmOption { label: "l".into(), action: Value::Null }] };
        let back: LlmContext = serde_json::from_value(serde_json::to_value(&ctx).unwrap()).unwrap();
        assert_eq!(back.options[0].label, "l");
    }
}

#[cfg(test)]
mod rng_compat_tests {
    use super::{random_index, rng_from_seed, shuffle};
    use rand::seq::SliceRandom;
    use rand::Rng as _;

    #[test]
    fn random_index_preserves_the_native_u64_stream() {
        for seed in 0..64 {
            let (mut actual, mut native) = (rng_from_seed(seed), rng_from_seed(seed));
            let expected = native.gen_range(0u64..6) as usize;
            assert_eq!(random_index(&mut actual, 6), expected);
            assert_eq!(actual.gen::<u64>(), native.gen::<u64>(), "seed {seed}");
        }
    }

    #[test]
    fn stable_shuffle_matches_rand_08_for_card_sized_slices() {
        for seed in 0..32 {
            let (mut actual_rng, mut rand_rng) = (rng_from_seed(seed), rng_from_seed(seed));
            let (mut actual, mut rand_shuffle): (Vec<_>, Vec<_>) = ((0..54).collect(), (0..54).collect());
            shuffle(&mut actual, &mut actual_rng);
            rand_shuffle.shuffle(&mut rand_rng);
            assert_eq!(actual, rand_shuffle, "shuffle differs for seed {seed}");
            assert_eq!(actual_rng.gen::<u64>(), rand_rng.gen::<u64>(), "RNG stream differs for seed {seed}");
        }
    }
}
