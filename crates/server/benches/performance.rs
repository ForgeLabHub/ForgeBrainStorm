//! Micro-benchmarks for the domain layer: the hot paths every WebSocket event
//! touches. Run with `cargo bench -p brainstorm`.

use brainstorm::domain::mode::GameMode;
use brainstorm::domain::player::Player;
use brainstorm::domain::room::{Room, RoomSettings};
use criterion::{black_box, criterion_group, criterion_main, BatchSize, Criterion};

fn room() -> Room {
    Room::new(
        "ABC123".to_string(),
        1,
        "host".to_string(),
        RoomSettings::default(),
    )
}

fn bench_room_creation(c: &mut Criterion) {
    c.bench_function("room_creation", |b| {
        b.iter(|| {
            Room::new(
                black_box("ABC123".to_string()),
                black_box(1),
                black_box("host".to_string()),
                black_box(RoomSettings::default()),
            )
        })
    });
}

fn bench_player_creation(c: &mut Criterion) {
    c.bench_function("player_creation", |b| {
        b.iter(|| {
            Player::new(
                black_box("sid-1".to_string()),
                black_box("player1".to_string()),
                black_box(Some(2)),
                black_box(Some("player1".to_string())),
            )
        })
    });
}

fn bench_game_mode_parsing(c: &mut Criterion) {
    c.bench_function("game_mode_parsing", |b| {
        b.iter(|| GameMode::parse(black_box("classic")))
    });
}

fn bench_speed_ratio(c: &mut Criterion) {
    c.bench_function("speed_ratio", |b| {
        let room = room();
        b.iter(|| black_box(&room).speed_ratio())
    });
}

fn bench_team_assignment(c: &mut Criterion) {
    c.bench_function("team_assignment", |b| {
        b.iter_batched(
            || {
                let mut room = room();
                room.settings.mode = GameMode::Team;
                for index in 0..10 {
                    room.players.insert(
                        format!("sid-{index}"),
                        Player::new(
                            format!("sid-{index}"),
                            format!("player{index}"),
                            Some(index),
                            Some(format!("player{index}")),
                        ),
                    );
                }
                room
            },
            |mut room| room.assign_teams(),
            BatchSize::SmallInput,
        )
    });
}

criterion_group!(
    benches,
    bench_room_creation,
    bench_player_creation,
    bench_game_mode_parsing,
    bench_speed_ratio,
    bench_team_assignment
);
criterion_main!(benches);
