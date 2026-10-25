//! The game registry. Adding a game = add its crate as a dependency and one
//! line in [`plugins`].

use std::sync::OnceLock;

use pc_core::{GameMeta, GamePlugin, Plugin};

pub fn plugins() -> &'static [Box<dyn GamePlugin>] {
    static PLUGINS: OnceLock<Vec<Box<dyn GamePlugin>>> = OnceLock::new();
    PLUGINS.get_or_init(|| {
        vec![
            Box::new(Plugin::<pc_game_guandan::GuanDan>::default()),
            Box::new(Plugin::<pc_game_doudizhu::DouDiZhu>::default()),
            Box::new(Plugin::<pc_game_zhengshangyou::ZhengShangYou>::default()),
            Box::new(Plugin::<pc_game_holdem::Holdem>::default()),
        ]
    })
}

pub fn plugin(id: &str) -> Option<&'static dyn GamePlugin> {
    plugins().iter().find(|p| p.meta().id == id).map(|b| b.as_ref())
}

pub fn catalog() -> Vec<GameMeta> {
    plugins().iter().map(|p| p.meta()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::{random_index, rng_from_seed, GameSession, Level, RuleError};
    use rand::Rng as _;
    use serde_json::{json, Value};

    #[test]
    fn registry() {
        let ids: Vec<String> = catalog().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["guandan", "doudizhu", "zhengshangyou", "texas-holdem"]);
        for id in &ids {
            assert_eq!(&plugin(id).unwrap().meta().id, id);
        }
        assert!(plugin("mahjong").is_none());
        assert!(std::ptr::eq(plugins(), plugins()), "built once");
    }

    /// Quick-finishing options per game.
    fn short_options(id: &str) -> Value {
        match id {
            "guandan" => json!({"startLevel": 14}),
            "zhengshangyou" | "doudizhu" => json!({"rounds": 1}),
            _ => json!({"mode": "cash", "maxHands": 4}),
        }
    }

    #[test]
    fn sessions_through_the_erased_interface() {
        for p in plugins() {
            let meta = p.meta();
            let id = meta.id.clone();
            let mut rng = rng_from_seed(3);
            let players = meta.default_players as usize;
            // Defaults (explicit or null) work; bad options and player counts are BadInput.
            let defaults = p.default_options();
            assert!(defaults.is_object());
            p.new_session(&defaults, players, &mut rng).unwrap();
            p.new_session(&Value::Null, players, &mut rng).unwrap();
            p.new_session(&json!({}), players, &mut rng).unwrap();
            assert!(matches!(p.new_session(&json!(7), players, &mut rng), Err(RuleError::BadInput(_))), "{id}");
            assert!(matches!(p.new_session(&json!({"decks": "two", "startLevel": "x", "mode": 3, "rounds": "x"}), players, &mut rng), Err(RuleError::BadInput(_))), "{id}");
            assert!(matches!(p.new_session(&Value::Null, meta.max_players as usize + 1, &mut rng), Err(RuleError::BadInput(_))), "{id}");
            assert!(matches!(p.new_session(&Value::Null, meta.min_players as usize - 1, &mut rng), Err(RuleError::BadInput(_))), "{id}");
            assert!(p.restore(&json!({"nope": 1})).is_err());
            assert!(p.bot_decide(&json!([]), 0, Level::Easy, &mut rng).is_err());
            assert!(p.query(&json!(null), &json!({"type": "hints"})).is_err());
            assert!(p.llm_context(&json!(null), 0).is_err());

            let mut s: Box<dyn GameSession> = p.new_session(&short_options(&id), players, &mut rng).unwrap();
            assert_eq!(s.game_id(), id);
            let mut steps = 0;
            while s.outcome().is_none() {
                let actors = s.to_act();
                assert!(!actors.is_empty(), "{id}: stuck");
                for seat in actors {
                    let view = s.view(Some(seat));
                    // Garbage actions are BadInput, never a panic.
                    for junk in [json!(null), json!({"type": "fly"}), json!({"type": "play", "combo": 1}), json!("pass")] {
                        assert!(matches!(s.apply(seat, &junk, &mut rng), Err(RuleError::BadInput(_))), "{id}: {junk}");
                    }
                    if steps % 9 == 0 {
                        // Queries: a bad one fails cleanly, hints (where supported) answer.
                        assert!(p.query(&view, &json!({"type": "??"})).is_err());
                        let _ = p.query(&view, &json!({"type": "hints"}));
                        if let Some(ctx) = p.llm_context(&view, seat).unwrap() {
                            let pick = ctx.options[random_index(&mut rng, ctx.options.len())].action.clone();
                            p.restore(&s.snapshot()).unwrap().apply(seat, &pick, &mut rng).unwrap();
                        }
                        // Snapshot / restore mid-match keeps playing identically.
                        let restored = p.restore(&s.snapshot()).unwrap();
                        assert_eq!(restored.view(Some(seat)), view);
                        assert_eq!(restored.to_act(), s.to_act());
                        s = restored;
                    }
                    let level = [Level::Easy, Level::Normal][steps % 2];
                    let action = p.bot_decide(&view, seat, level, &mut rng).unwrap();
                    s.apply(seat, &action, &mut rng).unwrap_or_else(|e| panic!("{id}: bot {action} rejected: {e}"));
                }
                steps += 1;
                assert!(steps < 20_000, "{id}: no progress");
            }
            let out = s.outcome().unwrap();
            assert_eq!(out.scores.len(), players);
            assert_eq!(out.scores.iter().sum::<i64>(), 0, "{id}");
            assert!(s.to_act().is_empty());
            assert_eq!(s.hands().len(), players);
            assert!(s.view(None).is_object());
        }
    }
}
