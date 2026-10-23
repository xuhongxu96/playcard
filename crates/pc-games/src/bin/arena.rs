//! Bot-vs-bot arena: `cargo run --release -p pc-games --bin arena -- <game> <levelA> <levelB> [matches] [players] [options-json]`
//!
//! Even seats play level A, odd seats level B (in 掼蛋 that is team vs team).
//! Prints the average score per seat group.

use pc_core::{rng_from_seed, Level};
use serde_json::Value;

fn level(s: &str) -> Level {
    serde_json::from_value(Value::String(s.into())).expect("level: easy|normal|hard|master")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let game = args.get(1).map(String::as_str).unwrap_or("zhengshangyou");
    let (a, b) = (level(args.get(2).map_or("master", String::as_str)), level(args.get(3).map_or("normal", String::as_str)));
    let matches: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(20);
    let plugin = pc_games::plugin(game).expect("unknown game");
    let players = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(plugin.meta().default_players as usize);
    let (mut score_a, mut score_b) = (0i64, 0i64);
    let (mut wins_a, mut wins_b) = (0u32, 0u32);
    // 掼蛋: per-deal level gain for team A (even seats), a much finer signal than match wins.
    let (mut deals, mut deal_score) = (0u32, 0i64);
    for m in 0..matches {
        let mut rng = rng_from_seed(1000 + m);
        let opts: Value = args.get(6).map(|s| serde_json::from_str(s).expect("options JSON")).unwrap_or(Value::Null);
        let mut session = plugin.new_session(&opts, players, &mut rng).unwrap();
        let mut steps = 0;
        while session.outcome().is_none() && steps < 200_000 {
            for seat in session.to_act() {
                let lv = if seat % 2 == 0 { a } else { b };
                let view = session.view(Some(seat));
                let action = plugin.bot_decide(&view, seat, lv, &mut rng).unwrap();
                let before = session.view(None)["lastResult"].clone();
                session.apply(seat, &action, &mut rng).unwrap();
                let after = session.view(None)["lastResult"].clone();
                if after != before {
                    if let (Some(team), Some(up)) = (after["winnerTeam"].as_i64(), after["upgrade"].as_i64()) {
                        deals += 1;
                        deal_score += if team == 0 { up } else { -up };
                    }
                }
            }
            steps += 1;
        }
        let out = session.outcome().expect("match finished");
        if out.ranking[0].is_multiple_of(2) { wins_a += 1 } else { wins_b += 1 }
        for (s, sc) in out.scores.iter().enumerate() {
            if s % 2 == 0 { score_a += sc } else { score_b += sc }
        }
        eprintln!("match {m}: {:?} ({})", out.scores, out.summary);
    }
    // Per-seat averages: fair when the two sides hold different numbers of seats.
    let (na, nb) = (players.div_ceil(2), players / 2);
    println!(
        "per seat per match: {a:?} {:+.2}, {b:?} {:+.2}",
        score_a as f64 / (na as f64 * matches as f64),
        score_b as f64 / (nb as f64 * matches as f64)
    );
    if deals > 0 {
        println!("deals: {deals}, level gain for {a:?} per deal: {:+.3}", deal_score as f64 / deals as f64);
    }
    println!(
        "{game} ({players}p): {a:?} (even seats) total {score_a}, wins {wins_a} | {b:?} (odd seats) total {score_b}, wins {wins_b} | {matches} matches"
    );
}
