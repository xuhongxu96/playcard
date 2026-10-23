//! Live check of the language-model player against a real provider.
//!
//! ```text
//! PLAYCARD_LLM_KEY=... cargo run -p pc-llm --example live [model]
//! ```
//! The key is read from the environment only and never printed.

use pc_core::{rng_from_seed, Level};
use pc_llm::{decide, presets};
use serde_json::Value;

#[tokio::main]
async fn main() {
    let key = std::env::var("PLAYCARD_LLM_KEY").expect("set PLAYCARD_LLM_KEY");
    let mut profile = presets().into_iter().find(|p| p.id == "claude").unwrap();
    profile.api_key = key;
    profile.workspace_id = std::env::var("PLAYCARD_LLM_WORKSPACE").ok();
    if let Some(model) = std::env::args().nth(1) {
        profile.model = model;
    }
    println!("provider: {} / {}", profile.name, profile.model);

    for game in ["guandan", "zhengshangyou", "texas-holdem"] {
        let plugin = pc_games::plugin(game).unwrap();
        let mut rng = rng_from_seed(7);
        let players = plugin.meta().default_players as usize;
        let mut session = plugin.new_session(&Value::Null, players, &mut rng).unwrap();
        // Let local bots play a few moves so the position is not trivial.
        // Advance until the player to act has a real choice.
        for _ in 0..400 {
            let seat = session.to_act()[0];
            let v = session.view(Some(seat));
            if plugin.llm_context(&v, seat).unwrap().is_some_and(|c| c.options.len() >= 4) {
                break;
            }
            let a = plugin.bot_decide(&session.view(Some(seat)), seat, Level::Normal, &mut rng).unwrap();
            session.apply(seat, &a, &mut rng).unwrap();
        }
        let seat = session.to_act()[0];
        let view = session.view(Some(seat));
        let Some(ctx) = plugin.llm_context(&view, seat).unwrap() else {
            println!("{game}: no decision for seat {seat} now");
            continue;
        };
        let started = std::time::Instant::now();
        match decide(&profile, &ctx).await {
            Ok((action, choice)) => {
                let legal = session.apply(seat, &action, &mut rng).is_ok();
                println!(
                    "{game}: {} options → #{} {} | legal={legal} | {:.1}s\n    理由: {}",
                    ctx.options.len(),
                    choice.index,
                    ctx.options[choice.index].label,
                    started.elapsed().as_secs_f32(),
                    choice.reason
                );
            }
            Err(e) => println!("{game}: ERROR {e}"),
        }
    }
}
