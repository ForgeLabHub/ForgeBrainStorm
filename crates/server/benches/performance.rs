use brainstorm::domain::mode::GameMode;
use brainstorm::domain::player::Player;
use brainstorm::domain::room::{Room, RoomSettings};
use criterion::{black_box, criterion_group, criterion_main, Criterion};

fn bench_room_creation(c: &mut Criterion) {
    c.bench_function("room_creation", |b| {
        b.iter(|| {
            let settings = RoomSettings::default();
            Room::new(
                black_box("ABC123".to_string()),
                black_box(1),
                black_box("host".to_string()),
                black_box(settings),
            )
        })
    });
}

fn bench_player_addition(c: &mut Criterion) {
    c.bench_function("player_addition", |b| {
        b.iter(|| {
            let mut room = Room::new(
                "ABC123".to_string(),
                1,
                "host".to_string(),
                RoomSettings::default(),
            );
            let player = Player::new(black_box("player1".to_string()), black_box(2));
            room.add_player(black_box(player))
        })
    });
}

fn bench_game_mode_parsing(c: &mut Criterion) {
    c.bench_function("game_mode_parsing", |b| {
        b.iter(|| GameMode::parse(black_box("classic")))
    });
}

fn bench_room_settings_validation(c: &mut Criterion) {
    c.bench_function("room_settings_validation", |b| {
        b.iter(|| {
            let mut settings = RoomSettings::default();
            settings.validate()
        })
    });
}

criterion_group!(
    benches,
    bench_room_creation,
    bench_player_addition,
    bench_game_mode_parsing,
    bench_room_settings_validation
);
criterion_main!(benches);
