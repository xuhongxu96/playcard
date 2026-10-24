//! Single-observer information-set MCTS (SO-ISMCTS).
//!
//! Each iteration samples a determinization (a full state consistent with the
//! searching player's view), walks the shared tree restricted to actions legal
//! in that sample (UCB with availability counts), expands one node, plays a
//! fast rollout to the end of the deal and backs up per-seat rewards.
//!
//! No wall-clock timing is used, so it behaves identically natively and in WASM.

use pc_core::{random_index, Rng, Seat};

pub trait SearchGame {
    type State: Clone;
    type Action: Clone + PartialEq;

    /// The single seat to move, or `None` when the search horizon is reached.
    fn actor(state: &Self::State) -> Option<Seat>;
    /// Candidate actions (may be pruned to the promising ones).
    fn actions(state: &Self::State, seat: Seat) -> Vec<Self::Action>;
    fn apply(state: &mut Self::State, seat: Seat, action: &Self::Action);
    /// Cheap default policy used for rollouts.
    fn rollout_action(state: &Self::State, seat: Seat, rng: &mut Rng) -> Self::Action;
    /// Reward in `[0, 1]` for every seat once `actor` returns `None`.
    fn rewards(state: &Self::State) -> Vec<f32>;
}

#[derive(Clone, Copy, Debug)]
pub struct SearchConfig {
    pub iterations: usize,
    pub exploration: f32,
    /// Safety cap on rollout length.
    pub max_rollout: usize,
}

impl Default for SearchConfig {
    fn default() -> Self {
        SearchConfig { iterations: 500, exploration: 0.7, max_rollout: 400 }
    }
}

struct Node<A> {
    action: Option<A>,
    /// Seat that played `action` to reach this node.
    actor: Seat,
    visits: f32,
    reward: f32,
    avail: f32,
    children: Vec<usize>,
}

/// Per-root-action statistics: `(action, visits, mean reward)`.
pub type RootStats<A> = Vec<(A, f32, f32)>;

/// Run the search from `root_seat`'s perspective. `determinize` samples a full
/// state each iteration. Returns the most-visited root action.
pub fn search<G: SearchGame>(
    root_seat: Seat,
    determinize: impl FnMut(&mut Rng) -> G::State,
    cfg: SearchConfig,
    rng: &mut Rng,
) -> Option<G::Action> {
    let stats = search_stats::<G>(root_seat, determinize, cfg, rng);
    stats
        .into_iter()
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
        .map(|(a, _, _)| a)
}

/// Like [`search`] but returns the statistics of every root action.
pub fn search_stats<G: SearchGame>(
    root_seat: Seat,
    mut determinize: impl FnMut(&mut Rng) -> G::State,
    cfg: SearchConfig,
    rng: &mut Rng,
) -> RootStats<G::Action> {
    let mut nodes: Vec<Node<G::Action>> =
        vec![Node { action: None, actor: root_seat, visits: 0.0, reward: 0.0, avail: 0.0, children: vec![] }];

    // A single legal action needs no search.
    {
        let probe = determinize(rng);
        let acts = G::actions(&probe, root_seat);
        if acts.len() <= 1 {
            return acts.into_iter().map(|a| (a, 1.0, 1.0)).collect();
        }
    }

    for _ in 0..cfg.iterations {
        let mut state = determinize(rng);
        let mut path = vec![0usize];
        let mut node = 0usize;

        // Selection / expansion.
        while let Some(seat) = G::actor(&state) {
            let legal = G::actions(&state, seat);
            if legal.is_empty() {
                break;
            }
            let children = nodes[node].children.clone();
            let untried: Vec<&G::Action> = legal
                .iter()
                .filter(|a| !children.iter().any(|&c| nodes[c].action.as_ref() == Some(*a) && nodes[c].actor == seat))
                .collect();
            if !untried.is_empty() {
                let a = untried[random_index(rng, untried.len())].clone();
                G::apply(&mut state, seat, &a);
                nodes.push(Node { action: Some(a), actor: seat, visits: 0.0, reward: 0.0, avail: 0.0, children: vec![] });
                let id = nodes.len() - 1;
                nodes[node].children.push(id);
                path.push(id);
                break;
            }
            // All legal actions expanded: UCB among the available ones.
            let available: Vec<usize> = children
                .iter()
                .copied()
                .filter(|&c| nodes[c].actor == seat && nodes[c].action.as_ref().is_some_and(|a| legal.contains(a)))
                .collect();
            for &c in &available {
                nodes[c].avail += 1.0;
            }
            let best = *available
                .iter()
                .max_by(|&&a, &&b| {
                    let ucb = |i: usize| {
                        let n = &nodes[i];
                        n.reward / n.visits.max(1.0) + cfg.exploration * (n.avail.max(1.0).ln() / n.visits.max(1.0)).sqrt()
                    };
                    ucb(a).partial_cmp(&ucb(b)).unwrap()
                })
                .expect("legal actions are all expanded");
            let a = nodes[best].action.clone().unwrap();
            G::apply(&mut state, seat, &a);
            path.push(best);
            node = best;
        }

        // Rollout.
        let mut steps = 0;
        while let Some(seat) = G::actor(&state) {
            let a = G::rollout_action(&state, seat, rng);
            G::apply(&mut state, seat, &a);
            steps += 1;
            if steps > cfg.max_rollout {
                break;
            }
        }
        let rewards = G::rewards(&state);

        // Backpropagation: each node is credited from the view of the seat that chose it.
        for &id in &path {
            let n = &mut nodes[id];
            n.visits += 1.0;
            n.reward += rewards.get(n.actor as usize).copied().unwrap_or(0.0);
        }
    }

    nodes[0]
        .children
        .iter()
        .filter_map(|&c| {
            let n = &nodes[c];
            n.action.clone().map(|a| (a, n.visits, n.reward / n.visits.max(1.0)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::rng_from_seed;

    /// Nim: take 1–3 from a pile, taking the last stone wins. From 5 the only
    /// winning move is to take 1 (leaving a multiple of 4).
    struct Nim;

    impl SearchGame for Nim {
        type State = (u8, Seat, Option<Seat>);
        type Action = u8;

        fn actor(s: &Self::State) -> Option<Seat> {
            s.2.is_none().then_some(s.1)
        }
        fn actions(s: &Self::State, _: Seat) -> Vec<u8> {
            (1..=3).filter(|&k| k <= s.0).collect()
        }
        fn apply(s: &mut Self::State, seat: Seat, a: &u8) {
            s.0 -= a;
            if s.0 == 0 {
                s.2 = Some(seat);
            }
            s.1 = 1 - seat;
        }
        fn rollout_action(s: &Self::State, _: Seat, rng: &mut Rng) -> u8 {
            rand::Rng::gen_range(rng, 1..=s.0.min(3))
        }
        fn rewards(s: &Self::State) -> Vec<f32> {
            (0..2).map(|p| if s.2 == Some(p) { 1.0 } else { 0.0 }).collect()
        }
    }

    #[test]
    fn solves_small_nim() {
        let mut rng = rng_from_seed(7);
        let cfg = SearchConfig { iterations: 3000, ..SearchConfig::default() };
        assert_eq!(search::<Nim>(0, |_| (5, 0, None), cfg, &mut rng), Some(1));
        assert_eq!(search::<Nim>(0, |_| (7, 0, None), cfg, &mut rng), Some(3));
    }

    /// Seat 0 picks 1 or 2; then seat 1 is "to act" forever with no
    /// candidate actions in the tree but endless rollout moves.
    struct Endless;

    impl SearchGame for Endless {
        type State = (u32, Option<u8>);
        type Action = u8;

        fn actor(s: &Self::State) -> Option<Seat> {
            Some(if s.1.is_none() { 0 } else { 1 })
        }
        fn actions(s: &Self::State, _: Seat) -> Vec<u8> {
            if s.1.is_none() {
                vec![1, 2]
            } else {
                vec![]
            }
        }
        fn apply(s: &mut Self::State, _: Seat, a: &u8) {
            if s.1.is_none() {
                s.1 = Some(*a);
            }
            s.0 += 1;
        }
        fn rollout_action(_: &Self::State, _: Seat, _: &mut Rng) -> u8 {
            0
        }
        fn rewards(s: &Self::State) -> Vec<f32> {
            vec![if s.1 == Some(2) { 1.0 } else { 0.0 }, 0.0]
        }
    }

    #[test]
    fn empty_actions_and_rollout_cap() {
        let mut rng = rng_from_seed(1);
        let cfg = SearchConfig { iterations: 200, max_rollout: 5, ..SearchConfig::default() };
        assert_eq!(search::<Endless>(0, |_| (0, None), cfg, &mut rng), Some(2));
        // A single legal action needs no search.
        let stats = search_stats::<Endless>(1, |_| (0, Some(1)), cfg, &mut rng);
        assert!(stats.is_empty());
        let one = search_stats::<Nim>(0, |_| (1, 0, None), cfg, &mut rng);
        assert_eq!(one, vec![(1, 1.0, 1.0)]);
        assert_eq!(SearchConfig::default().iterations, 500);
    }
}
