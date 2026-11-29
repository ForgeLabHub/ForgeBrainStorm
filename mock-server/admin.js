/**
 * Admin endpoints for ForgeBrainStorm
 * Provides full control over rooms, users, and game state
 */

import express from 'express';
import { db, rooms } from './index.js';

const router = express.Router();

// Middleware to check admin role
function requireAdmin(req, res, next) {
    const token = req.cookies?.session_token;
    if (!token || !db.sessions.has(token)) {
        return res.status(401).json({ ok: false, error: 'Не авторизован' });
    }
    const userId = db.sessions.get(token);
    const user = Array.from(db.users.values()).find(u => u.id === userId);
    if (!user || user.role !== 'admin') {
        return res.status(403).json({ ok: false, error: 'Доступ запрещен' });
    }
    req.user = user;
    next();
}

// Log admin action
function logAdminAction(admin, action, targetType, targetId, targetName, details = {}) {
    db.auditLog.push({
        id: db.auditLog.length + 1,
        admin_id: admin.id,
        admin_username: admin.username,
        action,
        target_type: targetType,
        target_id: targetId,
        target_name: targetName,
        details,
        ip_address: '127.0.0.1',
        created_at: new Date(),
    });
}

// Get all rooms (including inactive)
router.get('/rooms', requireAdmin, (req, res) => {
    const allRooms = Array.from(db.rooms.values()).map(r => ({
        code: r.code,
        topic: r.topic,
        mode: r.mode,
        host_name: r.host_name,
        host_id: r.host_id,
        players_count: r.players.length,
        max_players: r.max_players,
        state: r.state,
        ai_provider: r.ai_provider,
        created_at: r.created_at,
        players: r.players.map(p => ({
            id: p.id,
            name: p.name,
            score: p.score,
            is_host: p.is_host,
            is_ready: p.is_ready,
        })),
    }));
    res.json({ ok: true, rooms: allRooms });
});

// Get room details with full state
router.get('/rooms/:code', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }
    res.json({ ok: true, room });
});

// Join any room as admin (spectator or player)
router.post('/rooms/:code/join', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const { as_spectator = false } = req.body;

    // Check if admin already in room
    const existing = room.players.find(p => p.user_id === req.user.id);
    if (existing) {
        return res.json({ ok: true, message: 'Вы уже в комнате', player: existing });
    }

    // Add admin to room
    const player = {
        id: `admin-${req.user.id}`,
        name: req.user.username,
        user_id: req.user.id,
        score: 0,
        is_host: false,
        is_ready: true,
        is_spectator: as_spectator,
        is_admin: true,
        lives: 3,
        infinite_lives: true,
        power_ups: [],
    };

    room.players.push(player);
    logAdminAction(req.user, 'join_room', 'room', room.code, room.code, { as_spectator });

    res.json({ ok: true, player });
});

// Leave room
router.post('/rooms/:code/leave', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    room.players = room.players.filter(p => p.user_id !== req.user.id);
    logAdminAction(req.user, 'leave_room', 'room', room.code, room.code);

    res.json({ ok: true });
});

// Take host control
router.post('/rooms/:code/take-host', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const oldHost = room.players.find(p => p.is_host);
    const admin = room.players.find(p => p.user_id === req.user.id);

    if (!admin) {
        return res.status(400).json({ ok: false, error: 'Вы не в комнате' });
    }

    // Remove host from previous host
    if (oldHost) {
        oldHost.is_host = false;
    }

    // Set admin as host
    admin.is_host = true;
    room.host_name = admin.name;

    logAdminAction(req.user, 'take_host', 'room', room.code, room.code, { 
        previous_host: oldHost?.name 
    });

    res.json({ ok: true, message: 'Вы теперь хост' });
});

// Change room topic
router.put('/rooms/:code/topic', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const { topic } = req.body;
    if (!topic || typeof topic !== 'string') {
        return res.status(400).json({ ok: false, error: 'Неверная тема' });
    }

    const oldTopic = room.topic;
    room.topic = topic;
    logAdminAction(req.user, 'change_topic', 'room', room.code, room.code, { 
        old_topic: oldTopic, 
        new_topic: topic 
    });

    res.json({ ok: true, topic });
});

// Change room mode
router.put('/rooms/:code/mode', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const { mode } = req.body;
    const validModes = ['classic', 'ffa', 'lives', 'blitz', 'team', 'coop'];
    if (!validModes.includes(mode)) {
        return res.status(400).json({ ok: false, error: 'Неверный режим' });
    }

    const oldMode = room.mode;
    room.mode = mode;
    logAdminAction(req.user, 'change_mode', 'room', room.code, room.code, { 
        old_mode: oldMode, 
        new_mode: mode 
    });

    res.json({ ok: true, mode });
});

// Change AI provider
router.put('/rooms/:code/ai-provider', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const { provider } = req.body;
    const validProviders = ['openai', 'anthropic', 'ollama', 'openrouter'];
    if (!validProviders.includes(provider)) {
        return res.status(400).json({ ok: false, error: 'Неверный AI провайдер' });
    }

    const oldProvider = room.ai_provider;
    room.ai_provider = provider;
    logAdminAction(req.user, 'change_ai_provider', 'room', room.code, room.code, { 
        old_provider: oldProvider, 
        new_provider: provider 
    });

    res.json({ ok: true, provider });
});

// Kick player from room
router.post('/rooms/:code/kick', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const { player_id, player_name } = req.body;
    let kickedPlayer;

    if (player_id) {
        kickedPlayer = room.players.find(p => p.id === player_id);
        room.players = room.players.filter(p => p.id !== player_id);
    } else if (player_name) {
        kickedPlayer = room.players.find(p => p.name === player_name);
        room.players = room.players.filter(p => p.name !== player_name);
    } else {
        return res.status(400).json({ ok: false, error: 'Укажите player_id или player_name' });
    }

    if (!kickedPlayer) {
        return res.status(404).json({ ok: false, error: 'Игрок не найден' });
    }

    logAdminAction(req.user, 'kick_player', 'player', kickedPlayer.id, kickedPlayer.name, {
        room: room.code
    });

    res.json({ ok: true, kicked: kickedPlayer.name });
});

// Mute player
router.post('/rooms/:code/mute', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const { player_id, player_name } = req.body;
    let player;

    if (player_id) {
        player = room.players.find(p => p.id === player_id);
    } else if (player_name) {
        player = room.players.find(p => p.name === player_name);
    } else {
        return res.status(400).json({ ok: false, error: 'Укажите player_id или player_name' });
    }

    if (!player) {
        return res.status(404).json({ ok: false, error: 'Игрок не найден' });
    }

    player.muted = true;
    logAdminAction(req.user, 'mute_player', 'player', player.id, player.name, {
        room: room.code
    });

    res.json({ ok: true, muted: player.name });
});

// Unmute player
router.post('/rooms/:code/unmute', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const { player_id, player_name } = req.body;
    let player;

    if (player_id) {
        player = room.players.find(p => p.id === player_id);
    } else if (player_name) {
        player = room.players.find(p => p.name === player_name);
    } else {
        return res.status(400).json({ ok: false, error: 'Укажите player_id или player_name' });
    }

    if (!player) {
        return res.status(404).json({ ok: false, error: 'Игрок не найден' });
    }

    player.muted = false;
    logAdminAction(req.user, 'unmute_player', 'player', player.id, player.name, {
        room: room.code
    });

    res.json({ ok: true, unmuted: player.name });
});

// Change player score
router.post('/rooms/:code/change-score', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    const { player_id, player_name, score_delta } = req.body;
    let player;

    if (player_id) {
        player = room.players.find(p => p.id === player_id);
    } else if (player_name) {
        player = room.players.find(p => p.name === player_name);
    } else {
        return res.status(400).json({ ok: false, error: 'Укажите player_id или player_name' });
    }

    if (!player) {
        return res.status(404).json({ ok: false, error: 'Игрок не найден' });
    }

    const oldScore = player.score;
    player.score += score_delta;
    logAdminAction(req.user, 'change_score', 'player', player.id, player.name, {
        room: room.code,
        old_score: oldScore,
        delta: score_delta,
        new_score: player.score
    });

    res.json({ ok: true, old_score: oldScore, new_score: player.score });
});

// Force start game
router.post('/rooms/:code/start-game', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    if (room.state !== 'waiting') {
        return res.status(400).json({ ok: false, error: 'Игра уже начата' });
    }

    room.state = 'playing';
    logAdminAction(req.user, 'force_start_game', 'room', room.code, room.code);

    res.json({ ok: true, message: 'Игра принудительно начата' });
});

// Force end game
router.post('/rooms/:code/end-game', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    room.state = 'finished';
    logAdminAction(req.user, 'force_end_game', 'room', room.code, room.code);

    res.json({ ok: true, message: 'Игра принудительно завершена' });
});

// Reset room to waiting state
router.post('/rooms/:code/reset', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    room.state = 'waiting';
    room.players.forEach(p => {
        p.score = 0;
        p.is_ready = false;
        p.lives = 3;
        p.power_ups = [];
    });

    logAdminAction(req.user, 'reset_room', 'room', room.code, room.code);

    res.json({ ok: true, message: 'Комната сброшена' });
});

// Close room
router.delete('/rooms/:code', requireAdmin, (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }

    db.rooms.delete(req.params.code.toUpperCase());
    logAdminAction(req.user, 'close_room', 'room', room.code, room.code, {
        players_count: room.players.length
    });

    res.json({ ok: true, message: 'Комната закрыта' });
});

// Get all users
router.get('/users', requireAdmin, (req, res) => {
    const users = Array.from(db.users.values()).map(u => ({
        id: u.id,
        username: u.username,
        role: u.role,
        xp: u.xp,
        coins: u.coins,
        games_played: u.games_played,
        wins: u.wins,
        created_at: u.created_at,
    }));
    res.json({ ok: true, users });
});

// Change user role
router.put('/users/:id/role', requireAdmin, (req, res) => {
    const user = Array.from(db.users.values()).find(u => u.id === parseInt(req.params.id));
    if (!user) {
        return res.status(404).json({ ok: false, error: 'Пользователь не найден' });
    }

    const { role } = req.body;
    const validRoles = ['player', 'cheater', 'admin'];
    if (!validRoles.includes(role)) {
        return res.status(400).json({ ok: false, error: 'Неверная роль' });
    }

    const oldRole = user.role;
    user.role = role;
    db.users.set(user.username, user);

    logAdminAction(req.user, 'change_role', 'user', user.id, user.username, {
        old_role: oldRole,
        new_role: role
    });

    res.json({ ok: true, role });
});

// Delete user
router.delete('/users/:id', requireAdmin, (req, res) => {
    const user = Array.from(db.users.values()).find(u => u.id === parseInt(req.params.id));
    if (!user) {
        return res.status(404).json({ ok: false, error: 'Пользователь не найден' });
    }

    db.users.delete(user.username);
    db.leaderboard.delete(user.id);

    logAdminAction(req.user, 'delete_user', 'user', user.id, user.username);

    res.json({ ok: true, message: 'Пользователь удален' });
});

// Get audit log
router.get('/audit-log', requireAdmin, (req, res) => {
    const { limit = 100, offset = 0 } = req.query;
    const logs = db.auditLog
        .slice()
        .reverse()
        .slice(offset, offset + limit);
    res.json({ ok: true, logs });
});

// Get system stats
router.get('/stats', requireAdmin, (req, res) => {
    const stats = {
        total_users: db.users.size,
        total_rooms: db.rooms.size,
        active_rooms: Array.from(db.rooms.values()).filter(r => r.state !== 'finished').length,
        total_sessions: db.sessions.size,
        audit_log_entries: db.auditLog.length,
        leaderboard_size: db.leaderboard.size,
    };
    res.json({ ok: true, stats });
});

export default router;
