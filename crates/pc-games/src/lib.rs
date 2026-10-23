//! The game registry. Adding a game = add its crate as a dependency and one
//! line in [`plugins`].

use std::sync::OnceLock;

use pc_core::{GameMeta, GamePlugin, Plugin};

pub fn plugins() -> &'static [Box<dyn GamePlugin>] {
    static PLUGINS: OnceLock<Vec<Box<dyn GamePlugin>>> = OnceLock::new();
    PLUGINS.get_or_init(|| {
        vec![
            Box::new(Plugin::<pc_game_guandan::GuanDan>::default()),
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
