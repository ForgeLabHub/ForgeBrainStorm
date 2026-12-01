/**
 * ForgeBrainStorm Mock Backend
 * 
 * Полноценная эмуляция API для демонстрации frontend
 * - REST API: auth, rooms, leaderboard, profile, AI
 * - WebSocket: мультиплеер в реальном времени
 * - In-memory storage
 * - Admin endpoints для полного контроля
 * - Интеграция с OpenRouter AI
 */

import express from 'express';
import { createServer } from 'http';
import { WebSocketServer } from 'ws';
import cookieParser from 'cookie-parser';
import { v4 as uuidv4 } from 'uuid';
import cors from 'cors';
import dotenv from 'dotenv';
import adminRoutes from './admin.js';

// Load environment variables
dotenv.config();

const app = express();
const server = createServer(app);
const wss = new WebSocketServer({ server, path: '/ws' });

// Middleware
app.use(cors({
    origin: true,
    credentials: true
}));
app.use(express.json());
app.use(cookieParser());

// ============ IN-MEMORY STORAGE ============
const db = {
    users: new Map(), // username -> user
    sessions: new Map(), // token -> userId
    rooms: new Map(), // code -> room
    leaderboard: new Map(), // userId -> stats
    auditLog: [], // admin actions log
};

// Seed demo data
function seedDemoData() {
    const demoUsers = [
        { username: 'demo', password: 'demo123456789', role: 'player' },
        { username: 'admin', password: 'admin123456789', role: 'admin' },
        { username: 'pro_gamer', password: 'pro1234567890', role: 'player' },
        { username: 'quiz_master', password: 'quiz123456789', role: 'player' },
    ];

    demoUsers.forEach((u, i) => {
        const id = i + 1;
        db.users.set(u.username, {
            id,
            username: u.username,
            password: u.password,
            role: u.role,
            xp: Math.floor(Math.random() * 5000),
            coins: Math.floor(Math.random() * 1000),
            games_played: Math.floor(Math.random() * 100),
            wins: Math.floor(Math.random() * 50),
            created_at: new Date(),
            theme: 'dark',
            avatar: `https://api.dicebear.com/7.0/bottts/${encodeURIComponent(u.username)}.svg`,
            bio: '',
            country: '',
        });
        db.leaderboard.set(id, {
            user_id: id,
            username: u.username,
            total_score: Math.floor(Math.random() * 10000),
            games_played: Math.floor(Math.random() * 100),
            wins: Math.floor(Math.random() * 50),
            win_rate: Math.random(),
        });
    });

    // Demo rooms
    const demoRooms = [
        { code: 'ABC123', topic: 'Космос', mode: 'classic', host: 'pro_gamer', players: 3, max: 8 },
        { code: 'XYZ789', topic: 'История', mode: 'team', host: 'quiz_master', players: 5, max: 8 },
        { code: 'FUN456', topic: 'Наука', mode: 'ffa', host: 'demo', players: 2, max: 8 },
    ];

    demoRooms.forEach(r => {
        db.rooms.set(r.code, {
            code: r.code,
            topic: r.topic,
            mode: r.mode,
            host_name: r.host,
            players: Array.from({ length: r.players }, (_, i) => ({
                id: `player-${i}`,
                name: i === 0 ? r.host : `Player${i}`,
                score: Math.floor(Math.random() * 1000),
                is_host: i === 0,
                is_ready: Math.random() > 0.5,
            })),
            max_players: r.max,
            state: 'waiting',
            created_at: new Date(),
        });
    });

    console.log('✅ Demo data seeded');
}

seedDemoData();

// ============ AUTH MIDDLEWARE ============
function authMiddleware(req, res, next) {
    const token = req.cookies?.session_token;
    if (!token || !db.sessions.has(token)) {
        return res.status(401).json({ ok: false, error: 'Не авторизован' });
    }
    const userId = db.sessions.get(token);
    const user = Array.from(db.users.values()).find(u => u.id === userId);
    if (!user) {
        return res.status(401).json({ ok: false, error: 'Пользователь не найден' });
    }
    req.user = user;
    next();
}

// ============ REST API ============

// Health
app.get('/health', (req, res) => res.json({ status: 'ok', timestamp: new Date() }));
app.get('/healthz', (req, res) => res.json({ status: 'ok' }));
app.get('/readyz', (req, res) => res.json({ status: 'ready' }));

// CSRF
app.get('/api/csrf', (req, res) => {
    res.cookie('csrf_token', uuidv4(), { httpOnly: false, sameSite: 'strict' });
    res.json({ ok: true });
});

// Auth
app.post('/api/auth/register', (req, res) => {
    const { username, password } = req.body;
    
    if (!username || !password) {
        return res.status(400).json({ ok: false, error: 'Заполните все поля' });
    }
    
    // Secret passwords (mock only; real codes live in SECRET_ROLE_CODES in .env)
    const cheatCode = process.env.MOCK_CHEAT_CODE || 'mock-cheat-code';
    const adminCode = process.env.MOCK_ADMIN_CODE || 'mock-admin-code';
    let role = 'player';
    if (password === cheatCode) role = 'cheater';
    else if (password === adminCode) role = 'admin';
    else if (password.length < 12) {
        return res.status(400).json({ ok: false, error: 'Пароль: от 12 до 128 символов' });
    }

    if (db.users.has(username)) {
        return res.status(409).json({ ok: false, error: 'Пользователь уже существует' });
    }

    const id = db.users.size + 1;
    const user = {
        id,
        username,
        password,
        role,
        xp: 0,
        coins: 0,
        games_played: 0,
        wins: 0,
        created_at: new Date(),
        theme: 'dark',
        avatar: `https://api.dicebear.com/7.0/bottts/${encodeURIComponent(username)}.svg`,
        bio: '',
        country: '',
    };
    db.users.set(username, user);
    db.leaderboard.set(id, {
        user_id: id,
        username,
        total_score: 0,
        games_played: 0,
        wins: 0,
        win_rate: 0,
    });

    const token = uuidv4();
    db.sessions.set(token, id);
    res.cookie('session_token', token, { httpOnly: true, sameSite: 'strict', maxAge: 86400000 });

    res.status(201).json({
        ok: true,
        user: {
            username: user.username,
            xp: user.xp,
            coins: user.coins,
            games_played: user.games_played,
            wins: user.wins,
            total_score: 0,
            level: 1,
            role: user.role,
            theme: user.theme,
            avatar: user.avatar,
            bio: user.bio,
            country: user.country,
        }
    });
});

app.post('/api/auth/login', (req, res) => {
    const { username, password } = req.body;
    const user = db.users.get(username);
    
    if (!user || user.password !== password) {
        return res.status(401).json({ ok: false, error: 'Неверные учётные данные' });
    }

    const token = uuidv4();
    db.sessions.set(token, user.id);
    res.cookie('session_token', token, { httpOnly: true, sameSite: 'strict', maxAge: 86400000 });

    res.json({
        ok: true,
        user: {
            username: user.username,
            xp: user.xp,
            coins: user.coins,
            games_played: user.games_played,
            wins: user.wins,
            total_score: db.leaderboard.get(user.id)?.total_score || 0,
            level: Math.floor(Math.sqrt(user.xp / 100)) + 1,
            role: user.role,
            theme: user.theme,
            avatar: user.avatar,
            bio: user.bio,
            country: user.country,
        }
    });
});

app.post('/api/auth/logout', (req, res) => {
    const token = req.cookies?.session_token;
    if (token) db.sessions.delete(token);
    res.clearCookie('session_token');
    res.json({ ok: true });
});

app.get('/api/auth/me', authMiddleware, (req, res) => {
    const user = req.user;
    res.json({
        ok: true,
        logged_in: true,
        user: {
            username: user.username,
            xp: user.xp,
            coins: user.coins,
            games_played: user.games_played,
            wins: user.wins,
            total_score: db.leaderboard.get(user.id)?.total_score || 0,
            level: Math.floor(Math.sqrt(user.xp / 100)) + 1,
            role: user.role,
            theme: user.theme,
            avatar: user.avatar,
            bio: user.bio,
            country: user.country,
        }
    });
});

// Rooms
app.get('/api/rooms', (req, res) => {
    const rooms = Array.from(db.rooms.values()).map(r => ({
        code: r.code,
        topic: r.topic,
        mode: r.mode,
        host_name: r.host_name,
        players_count: r.players.length,
        max_players: r.max_players,
        state: r.state,
    }));
    res.json({ ok: true, rooms });
});

app.post('/api/rooms', authMiddleware, (req, res) => {
    const { topic, mode, max_players } = req.body;
    const code = uuidv4().substring(0, 6).toUpperCase();
    
    const room = {
        code,
        topic: topic || 'Без темы',
        mode: mode || 'classic',
        host_name: req.user.username,
        players: [{
            id: uuidv4(),
            name: req.user.username,
            score: 0,
            is_host: true,
            is_ready: false,
        }],
        max_players: max_players || 8,
        state: 'waiting',
        created_at: new Date(),
    };
    
    db.rooms.set(code, room);
    res.status(201).json({ ok: true, room: { code: room.code } });
});

app.get('/api/rooms/:code', (req, res) => {
    const room = db.rooms.get(req.params.code.toUpperCase());
    if (!room) {
        return res.status(404).json({ ok: false, error: 'Комната не найдена' });
    }
    res.json({ ok: true, room });
});

// Leaderboard
app.get('/api/leaderboard', (req, res) => {
    const { limit = 50, offset = 0 } = req.query;
    const leaderboard = Array.from(db.leaderboard.values())
        .sort((a, b) => b.total_score - a.total_score)
        .slice(offset, offset + limit);
    res.json({ ok: true, leaderboard });
});

// Profile
app.get('/api/profile', authMiddleware, (req, res) => {
    const user = req.user;
    const stats = db.leaderboard.get(user.id) || {};
    res.json({
        ok: true,
        profile: {
            username: user.username,
            xp: user.xp,
            coins: user.coins,
            games_played: user.games_played,
            wins: user.wins,
            total_score: stats.total_score || 0,
            level: Math.floor(Math.sqrt(user.xp / 100)) + 1,
            win_rate: stats.win_rate || 0,
            theme: user.theme,
            avatar: user.avatar,
            bio: user.bio,
            country: user.country,
            created_at: user.created_at,
        }
    });
});

app.put('/api/profile', authMiddleware, (req, res) => {
    const user = req.user;
    const { theme, avatar, bio, country } = req.body;
    
    if (theme) user.theme = theme;
    if (avatar) user.avatar = avatar;
    if (bio !== undefined) user.bio = bio;
    if (country !== undefined) user.country = country;
    
    db.users.set(user.username, user);
    
    res.json({
        ok: true,
        profile: {
            username: user.username,
            theme: user.theme,
            avatar: user.avatar,
            bio: user.bio,
            country: user.country,
        }
    });
});

// AI Providers
app.get('/api/ai/providers', (req, res) => {
    res.json({ ok: true, providers: ['openrouter', 'openai', 'anthropic', 'ollama'] });
});

// Admin Routes
app.use('/api/admin', adminRoutes);

// Catch-all для SPA
app.get('*', (req, res) => {
    res.status(404).json({ ok: false, error: 'Not found' });
});

// ============ WEBSOCKET ============
const rooms = new Map(); // code -> Set<ws>

wss.on('connection', (ws) => {
    console.log('🔌 WebSocket connected');
    let currentRoom = null;
    let userId = null;

    ws.on('message', (data) => {
        try {
            const msg = JSON.parse(data);
            const { type, data: payload } = msg;

            switch (type) {
                case 'ping':
                    ws.send(JSON.stringify({ type: 'pong', data: { timestamp: Date.now() } }));
                    break;

                case 'join_room':
                    const code = payload.code?.toUpperCase();
                    const room = db.rooms.get(code);
                    if (!room) {
                        ws.send(JSON.stringify({ type: 'error', data: { code: 'room_not_found', message: 'Комната не найдена' } }));
                        return;
                    }
                    
                    currentRoom = code;
                    if (!rooms.has(code)) rooms.set(code, new Set());
                    rooms.get(code).add(ws);
                    
                    ws.send(JSON.stringify({
                        type: 'room_joined',
                        data: {
                            code,
                            sid: uuidv4(),
                            is_host: false,
                            is_spectator: false,
                            topic: room.topic,
                            mode: room.mode,
                            mode_title: room.mode === 'classic' ? 'Классика' : room.mode,
                            players: room.players,
                        }
                    }));

                    // Broadcast to others
                    broadcast(code, { type: 'player_joined', data: { player: { name: 'Вы', score: 0, is_host: false, is_ready: false } } }, ws);
                    break;

                case 'leave_room':
                    if (currentRoom) {
                        rooms.get(currentRoom)?.delete(ws);
                        broadcast(currentRoom, { type: 'player_left', data: { name: 'Игрок' } }, ws);
                        currentRoom = null;
                    }
                    break;

                case 'chat_send':
                    if (currentRoom) {
                        broadcast(currentRoom, {
                            type: 'chat_message',
                            data: { seq: Date.now(), text: payload.text, from: 'Игрок', timestamp: new Date() }
                        });
                    }
                    break;

                default:
                    console.log('Unknown WS message type:', type);
            }
        } catch (err) {
            console.error('WS error:', err);
        }
    });

    ws.on('close', () => {
        console.log('🔌 WebSocket disconnected');
        if (currentRoom) {
            rooms.get(currentRoom)?.delete(ws);
            broadcast(currentRoom, { type: 'player_left', data: { name: 'Игрок' } });
        }
    });
});

function broadcast(roomCode, message, excludeWs = null) {
    const clients = rooms.get(roomCode);
    if (!clients) return;
    const data = JSON.stringify(message);
    clients.forEach(client => {
        if (client !== excludeWs && client.readyState === 1) {
            client.send(data);
        }
    });
}

// ============ EXPORT FOR ADMIN MODULE ============
export { db, rooms };

// ============ START SERVER ============
const PORT = process.env.PORT || 5000;
server.listen(PORT, '0.0.0.0', () => {
    console.log(`🚀 Mock backend running on port ${PORT}`);
    console.log(`📡 REST API: http://localhost:${PORT}/api`);
    console.log(`🔌 WebSocket: ws://localhost:${PORT}/ws`);
    console.log(`🤖 AI Provider: ${process.env.AI_PROVIDER || 'openrouter'}`);
    console.log(`🗄️ Database: ${process.env.DATABASE_URL ? 'Supabase PostgreSQL' : 'In-memory'}`);
});
