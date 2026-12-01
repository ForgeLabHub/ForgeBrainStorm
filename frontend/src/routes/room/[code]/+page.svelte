<script lang="ts">
	import { confirmAction } from '$lib/confirm';
	import AdminDrawer from '$lib/components/AdminDrawer.svelte';
	import OwnerDrawer from '$lib/components/OwnerDrawer.svelte';
	import type { OwnerGhost, OwnerLogEntry, OwnerToggle } from '$lib/owner';
	import { currentUser } from '$lib/stores/auth';
	import { modeLabel } from '$lib/ui';
	import Icon, { type IconName } from '$lib/Icon.svelte';
	import { page } from '$app/stores';
	import { goto } from '$app/navigation';
	import { api } from '$lib/api';
        import { ws } from '$lib/ws';
	import { onMount, onDestroy } from 'svelte';
	import ChatPanel from '$lib/components/ChatPanel.svelte';
	import CheatPanel from '$lib/components/CheatPanel.svelte';
	import EmojiStorm from '$lib/components/EmojiStorm.svelte';
	import {
		EMOJI_PALETTE,
		TARGET_POWERS,
		type ChatMessage,
		type ActiveEffect,
		type CheatBudget,
		type CheatCooldowns,
		type CheatLimits,
		type CheatPowerKind,
		type CheatTarget,
		type CheatTotals,
		type EffectKind,
		type EmojiThrow
	} from '$lib/chat';

	const roomCode = ($page.params.code ?? '').toUpperCase();

	type Player = {
		id?: string;
		name: string;
		score: number;
		lives?: number;
		infinite_lives?: boolean;
		team?: number | null;
		streak?: number;
		eliminated?: boolean;
		disconnected?: boolean;
		is_host: boolean;
		is_ready: boolean;
		muted?: boolean;
		hijacked?: boolean;
		username?: string;
	};

	type TeamScore = { team: number; name: string; score: number };

	type PowerUpKind = 'double_points' | 'freeze_time' | 'remove_two_options';

	const POWER_UP_META: Record<PowerUpKind, { icon: IconName; label: string }> = {
		double_points: { icon: 'bolt', label: '×2 очки' },
		freeze_time: { icon: 'hourglass', label: '+10 сек' },
		remove_two_options: { icon: 'scissors', label: '−2 варианта' },
	};

	type Question = {
		question: string;
		options: string[];
		category?: string;
		time_limit: number;
	};

	let players: Player[] = $state([]);
	let question: Question | null = $state(null);
	let selectedAnswer: number | null = $state(null);
	let timeLeft = $state(0);
	let gamePhase: 'waiting' | 'preparing' | 'playing' | 'result' | 'finished' = $state('waiting');
	let questionSource = $state('');
	let isHost = $state(false);
	let adminOpen = $state(false);
	let isAdmin = $derived($currentUser?.role === 'admin' || $currentUser?.role === 'owner');
	let isOwner = $derived($currentUser?.role === 'owner');
	let ownerOpen = $state(false);
	let ownerToggles = $state<OwnerToggle>({ ghost: false, infinite_cheats: false, cheat: false });
	let ownerGhosts = $state<OwnerGhost[]>([]);
	let ownerLog = $state<OwnerLogEntry[]>([]);
	let ownerBusy = $state(false);

	/** Owner console messages ride the same socket as everything else. */
	function ownerSend(type: string, data: Record<string, unknown> = {}) {
		ws.send(type, data);
		if (type === 'owner_ai_prompt') {
			ownerBusy = true;
			ownerLog = [...ownerLog, { kind: 'prompt', text: String(data.text ?? '') }];
		}
	}

	/** Swap the trailing "thinking" line for the model's answer. */
	function ownerSettle(entry: OwnerLogEntry) {
		const withoutThinking = ownerLog.filter(
			(item, index) => !(item.kind === 'thinking' && index === ownerLog.length - 1)
		);
		ownerLog = [...withoutThinking, entry];
		ownerBusy = false;
	}
	let spectating = $state(false);
	let copied = $state(false);
	let topic = $state('');
	let mode = $state('');
	let error = $state('');
	let roomMissing = $state(false);
	let timerInterval: ReturnType<typeof setInterval> | null = null;
	type ResultKind = 'correct' | 'wrong' | 'timeout';
	let lastResult: { kind: ResultKind; correctIndex: number; explanation: string; player_answers?: any[] } | null = $state(null);
	let finalLeaderboard: any[] | null = $state(null);
	let powerUps: PowerUpKind[] = $state([]);
	let cheatBudget: CheatBudget | null = $state(null);
	let cheatLimits: CheatLimits = $state({} as CheatLimits);
	let cheatTotals: CheatTotals | null = $state(null);
	let cheatCooldowns: CheatCooldowns = $state({});
	// Powers whose use is in flight: the server answers every attempt with
	// `cheat_state` or an error, so the panel shows progress instead of letting a
	// double click spend two charges.
	let cheatPending: CheatPowerKind[] = $state([]);
	let cheatNoticeTone: 'info' | 'success' | 'warn' | 'error' = $state('info');
	// Display → canonical option mapping handed out by `chaos`. `null` means the
	// player sees the question as written, so an answer index needs no
	// translation before it is sent.
	let optionOrder: number[] | null = $state(null);
	// Timed effects are deadlines, not frozen counters: the server sends "seconds
	// left" once, and a badge that never moves would lie about a shield that has
	// already expired.
	let effectDeadlines = $state<Partial<Record<EffectKind, number>>>({});
	let effectClock = $state(Date.now());
	let effects = $derived<ActiveEffect[]>(
		(Object.entries(effectDeadlines) as [EffectKind, number][])
			.map(([kind, until]) => ({
				kind,
				seconds: Math.max(0, Math.ceil((until - effectClock) / 1000))
			}))
			.filter((effect) => effect.seconds > 0)
	);
	let crownArmed = $state(false);
	let questionIndex = $state(0);

	const EFFECT_LABELS: Record<string, string> = {
		shield: 'Щит',
		chaos: 'Хаос',
		overclock: 'Разгон',
		phantom: 'Скрытность',
		curse: 'Сглаз',
		magnet: 'Магнит'
	};

	/** Options in the order this player sees them. */
	let displayOptions: string[] = $derived.by(() => {
		const current: Question | null = question;
		const order: number[] | null = optionOrder;
		if (!current) return [];
		if (!order) return current.options;
		return order.map((canonical) => current.options[canonical] ?? '');
	});

	/** Canonical index → what this player calls it. */
	function toDisplayIndex(canonical: number | null | undefined): number | null {
		if (typeof canonical !== 'number') return null;
		if (!optionOrder) return canonical;
		const found = optionOrder.indexOf(canonical);
		return found === -1 ? canonical : found;
	}
	let myId = $state('');
	// `room_joined` may arrive before the roster, so resolve the local
	// display name from `players` instead of snapshotting it once.
	let myName = $derived(players.find((player) => player.id === myId)?.name ?? '');
	let chatMessages = $state<ChatMessage[]>([]);
	let chatMuted = $state(false);
	let chatLocked = $state(false);
	// Blindness is a deadline, not a counter: a reload restores it from `status`,
	// and a counter restored that way would never reach zero again.
	let blindUntil = $state(0);
	let blindClock = $state(Date.now());
	let blindSeconds = $derived(Math.max(0, Math.ceil((blindUntil - blindClock) / 1000)));
	// One ticker drives the blind overlay, the effect chips and the cooldowns:
	// per-event timers drift, double up after a reconnect and never stop.
	let uiTimer: ReturnType<typeof setInterval> | null = null;
	let throws = $state<EmojiThrow[]>([]);
	let throwSeq = 0;
	let cheatReveal: number | null = $state(null);
	let cheatNotice = $state('');
	let announcement = $state('');
	let announcementTimer: ReturnType<typeof setTimeout> | undefined;
	let hiddenOptions: number[] = $state([]);
	let eliminated = $state(false);
	let modeTitle = $state('');
	let persisted = $state(true);
	let reconnecting = $state(false);
	let connectionLost = $state(false);
	let connectionQuality: 'excellent' | 'good' | 'poor' | 'lost' = $state('excellent');
	let pingLatency = $state(0);

	// Admin "show this player what we know" notice: a card the admin can push to
	// exactly this socket.
	type InfoNotice = {
		title?: string;
		message?: string;
		room?: { code?: string; topic?: string };
		sent_at?: string;
		player?: {
			display_name?: string;
			is_host?: boolean;
			is_spectator?: boolean;
			joined_secs?: number;
			client?: {
				ip?: string | null;
				country?: string | null;
				region?: string | null;
				city?: string | null;
				user_agent?: string | null;
				language?: string | null;
				connected_at?: string | null;
			};
		};
	};
	let infoNotice = $state<InfoNotice | null>(null);

	type Proposal = {
		id: string;
		proposer_sid: string;
		proposer_name: string;
		proposal_type: string;
		value: string;
		description: string;
		vote_count: number;
		voted_by: string[];
		active: boolean;
		created_at_secs: number;
	};
	let proposals = $state<Proposal[]>([]);
	let proposalKind = $state('topic');
	let proposalValue = $state('');
	let proposalError = $state('');
	let providerOptions = $state<string[]>([]);
	let proposalNotice = $state('');

	// Sorting `players` in place inside markup mutates state during render;
	// every view reads this derived copy instead.
	let ranked = $derived([...players].sort((a, b) => b.score - a.score));
	// Everyone still in the game except me: the pool of possible targets.
	let cheatTargets: CheatTarget[] = $derived(
		players
			.filter((player) => player.id && player.id !== myId && !player.eliminated)
			.map((player) => ({ id: player.id as string, name: player.name }))
	);
	// The server sends authoritative totals in `teams` (two sides in team mode,
	// one shared side in coop). The client only computes them before game_over.
	let serverTeams: TeamScore[] = $state([]);
	let isCoop = $derived(mode === 'coop');
	let teamScores = $derived<TeamScore[]>(
		serverTeams.length > 0
			? [...serverTeams].sort((a, b) => b.score - a.score)
			: isCoop
				? [{ team: 0, name: 'Все вместе', score: players.reduce((sum, p) => sum + p.score, 0) }]
			: mode === 'team'
				? [
						{ team: 0, name: 'Синие', score: players.filter((p) => p.team === 0).reduce((sum, p) => sum + p.score, 0) },
						{ team: 1, name: 'Красные', score: players.filter((p) => p.team === 1).reduce((sum, p) => sum + p.score, 0) }
					].sort((a, b) => b.score - a.score)
				: []
	);

	const PROPOSAL_KINDS = [
		{ value: 'topic', label: 'Тема' },
		{ value: 'mode', label: 'Режим' },
		{ value: 'difficulty', label: 'Сложность' },
		{ value: 'question_count', label: 'Вопросов' },
		{ value: 'num_options', label: 'Вариантов' },
		{ value: 'timer_secs', label: 'Секунд на вопрос' },
		{ value: 'ai_provider', label: 'ИИ-провайдер' }
	];
	const PROPOSAL_MODES = [
		{ value: 'classic', label: 'Классика' },
		{ value: 'ffa', label: 'Каждый за себя' },
		{ value: 'lives', label: 'На выживание' },
		{ value: 'blitz', label: 'Блиц' },
		{ value: 'team', label: 'Команды' },
		{ value: 'sandbox', label: 'Тренировка' },
		{ value: 'coop', label: 'Кооператив' },
		{ value: 'svoyaigra', label: 'Своя Игра' },
		{ value: 'sudden', label: 'Внезапная смерть' },
		{ value: 'marathon', label: 'Марафон' }
	];
	const PROPOSAL_RANGES: Record<string, [number, number]> = {
		question_count: [5, 30],
		num_options: [2, 6],
		timer_secs: [10, 120]
	};
	const SETTING_LABELS: Record<string, string> = Object.fromEntries(
		PROPOSAL_KINDS.map((kind) => [kind.value, kind.label])
	);

	onMount(() => {
		uiTimer = setInterval(() => {
			blindClock = Date.now();
			effectClock = blindClock;
		}, 500);

		// Save room code to sessionStorage for reconnection after page reload
		if (typeof sessionStorage !== 'undefined') {
			sessionStorage.setItem('currentRoom', roomCode);
			sessionStorage.setItem('currentRoomTimestamp', Date.now().toString());
		}

		ws.connect();
		ws.on('connected', () => {
			connectionLost = false;
			reconnecting = false;
			connectionQuality = 'excellent';
			ws.send('join_room', { code: roomCode });
		});
		ws.on('disconnected', () => {
			connectionLost = true;
			reconnecting = true;
			connectionQuality = 'lost';
		});
		ws.on('ping', (data: any) => {
			// Respond to ping with pong
			const timestamp = data?.timestamp || Date.now();
			ws.send('pong', { timestamp, clientTime: Date.now() });
		});
		ws.on('pong', (data: any) => {
			// Calculate latency from pong response
			const clientTime = data?.clientTime || Date.now();
			const latency = Date.now() - clientTime;
			pingLatency = latency;
			
			// Update connection quality based on latency
			if (latency < 100) {
				connectionQuality = 'excellent';
			} else if (latency < 300) {
				connectionQuality = 'good';
			} else if (latency < 1000) {
				connectionQuality = 'poor';
			} else {
				connectionQuality = 'lost';
			}
		});
		ws.on('reconnect_failed', () => {
			reconnecting = false;
			error = 'Не удалось переподключиться. Обновите страницу.';
		});
		ws.on('room_joined', (data: any) => {
			isHost = data.is_host;
			spectating = Boolean(data.is_spectator);
			myId = typeof data.sid === 'string' ? data.sid : '';
			topic = data.topic || '';
			mode = data.mode || 'classic';
			modeTitle = data.mode_title || '';
			if (data.players) {
				players = data.players.map((p: any) => ({
					name: p.name ?? p.display_name ?? p.username,
					score: p.score || 0,
					lives: p.lives,
					infinite_lives: p.infinite_lives,
					team: p.team ?? null,
					streak: p.streak ?? 0,
					eliminated: p.eliminated || false,
						id: p.id,
												muted: p.muted || false,
						hijacked: p.hijacked || false,
					is_host: p.is_host || false,
					is_ready: p.is_ready || false,
					username: p.name ?? p.username,
				}));
			}
		});
		ws.on('players_updated', (data: any) => {
			if (data?.players) {
				players = data.players.map((p: any) => ({
					name: p.name ?? p.display_name ?? p.username,
					score: p.score || 0,
					lives: p.lives,
					infinite_lives: p.infinite_lives,
					eliminated: p.eliminated || false,
						id: p.id,
												muted: p.muted || false,
						hijacked: p.hijacked || false,
					is_host: p.is_host || false,
					is_ready: p.is_ready || false,
					username: p.name ?? p.username,
				}));
			}
		});
		// ── Owner console ───────────────────────────────────
		ws.on('owner_state', (data: any) => {
			ownerToggles = {
				ghost: Boolean(data?.ghost),
				infinite_cheats: Boolean(data?.infinite_cheats),
				cheat: Boolean(data?.cheat)
			};
		});
		// Ghosts travel on their own channel: only owner sockets receive it.
		ws.on('ghosts_updated', (data: any) => {
			ownerGhosts = Array.isArray(data?.players) ? data.players : [];
		});
		ws.on('owner_ai_thinking', () => {
			ownerBusy = true;
			ownerLog = [...ownerLog, { kind: 'thinking' }];
		});
		ws.on('owner_ai_answer', (data: any) => {
			ownerSettle({ kind: 'answer', text: String(data?.reply ?? '') });
		});
		ws.on('owner_ai_plan', (data: any) => {
			if (!data?.steps?.length) return;
			ownerSettle({ kind: 'plan', plan: data });
		});
		ws.on('owner_ai_result', (data: any) => {
			const results = Array.isArray(data?.results) ? data.results : [];
			const lines = results.map((item: any) =>
				item.ok ? `✓ ${item.summary}` : `✗ ${item.summary}: ${item.error}`
			);
			ownerLog = [
				...ownerLog,
				{ kind: 'result', text: lines.join('\n') || 'Готово', ok: results.every((item: any) => item.ok) }
			];
			ownerBusy = false;
		});
		ws.on('owner_ai_error', (data: any) => {
			ownerSettle({ kind: 'error', text: String(data?.message ?? 'Ошибка') });
		});
		ws.on('owner_ai_cancelled', () => {
			ownerLog = [...ownerLog, { kind: 'answer', text: 'План отменён' }];
		});
		ws.on('owner_action_result', (data: any) => {
			const text = data?.ok ? `✓ ${data.summary}` : `✗ ${data.summary}: ${data?.error}`;
			ownerLog = [...ownerLog, { kind: 'action', text, ok: Boolean(data?.ok) }];
		});

		ws.on('team_changed', (data: any) => {
			// `portal` (and any future team move) rewrites the player's side; without
			// this the team scoreboards keep counting the old one until a reload.
			const name = String(data?.player ?? '');
			const team = typeof data?.team === 'number' ? data.team : null;
			if (name === '' || team === null) return;
			players = players.map((player) =>
				player.name === name ? { ...player, team } : player
			);
			cheatNotice = `Вы в команде «${data?.team_name ?? team}»`;
			cheatNoticeTone = 'success';
		});
		ws.on('player_joined', (data: any) => {
			if (data?.player) {
				const playerName = data.player.name ?? data.player.username;
				players = [...players, {
					name: data.player.name ?? data.player.display_name ?? data.player.username,
					score: data.player.score || 0,
					lives: data.player.lives,
					infinite_lives: data.player.infinite_lives,
					team: data.player.team ?? null,
					streak: data.player.streak ?? 0,
					eliminated: data.player.eliminated || false,
						id: data.player.id,
												muted: data.player.muted || false,
						hijacked: data.player.hijacked || false,
					is_host: data.player.is_host || false,
					is_ready: data.player.is_ready || false,
					username: data.player.username,
				}];
				// Show notification
				error = `${playerName} присоединился к игре`;
				setTimeout(() => {
					if (error === `${playerName} присоединился к игре`) {
						error = '';
					}
				}, 3000);
			}
		});
		ws.on('player_left', (data: any) => {
			const playerName = data?.name ?? data?.username;
			players = players.filter(p => p.name !== playerName);
			// Show notification
			error = `${playerName} покинул игру`;
			setTimeout(() => {
				if (error === `${playerName} покинул игру`) {
					error = '';
				}
			}, 3000);
		});
		ws.on('player_disconnected', (data: any) => {
			const playerName = data?.name ?? data?.username;
			players = players.map(p => p.name === playerName ? {...p, disconnected: true} : p);
			// Show notification
			error = `${playerName} отключился`;
			setTimeout(() => {
				if (error === `${playerName} отключился`) {
					error = '';
				}
			}, 3000);
		});
		ws.on('player_reconnected', (data: any) => {
			const playerName = data?.name ?? data?.username;
			players = players.map(p => p.name === playerName ? {...p, disconnected: false} : p);
			// Show notification
			error = `${playerName} переподключился`;
			setTimeout(() => {
				if (error === `${playerName} переподключился`) {
					error = '';
				}
			}, 3000);
		});
		void api
			.aiProviders()
			.then((response) => {
				providerOptions = response.providers ?? [];
			})
			.catch(() => {
				providerOptions = [];
			});
		ws.on('power_ups', (data: any) => {
			powerUps = Array.isArray(data?.items) ? data.items : [];
		});
		ws.on('cheat_state', (data: any) => {
			const powers = data?.powers;
			// The server sends the full budget; the panel hides what is at zero.
			cheatBudget =
				powers && typeof powers.peek === 'number' ? (powers as CheatBudget) : null;
			cheatLimits =
				data?.limits && typeof data.limits === 'object'
					? (data.limits as CheatLimits)
					: ({} as CheatLimits);
			cheatTotals =
				data?.total && typeof data.total.remaining === 'number'
					? { remaining: data.total.remaining, limit: Number(data.total.limit ?? 0) }
					: null;
			cheatCooldowns =
				data?.cooldowns && typeof data.cooldowns === 'object'
					? (data.cooldowns as CheatCooldowns)
					: {};
			// The snapshot is the answer to whatever we were waiting for.
			cheatPending = [];
		});
		ws.on('cheat_reveal', (data: any) => {
			// The index is canonical; show it where this player sees it.
			cheatReveal = toDisplayIndex(Number(data?.correct_index));
			cheatNotice = 'Верный ответ подсвечен';
			cheatNoticeTone = 'success';
		});
		ws.on('options_shuffled', (data: any) => {
			// Only the current question matters: an order from a question that
			// already ended would mislabel the options.
			if (typeof data?.index === 'number' && data.index !== questionIndex) return;
			const previous = optionOrder;
			const next = Array.isArray(data?.order) ? (data.order as number[]) : null;
			optionOrder = next;
			// A shuffle after the answer was locked moves the option under the
			// highlight: follow it, or the player sees a different answer ticked than
			// the one being scored.
			if (selectedAnswer !== null) {
				const canonical = previous ? (previous[selectedAnswer] ?? selectedAnswer) : selectedAnswer;
				const found = next ? next.indexOf(canonical) : canonical;
				selectedAnswer = found === -1 ? canonical : found;
			}
		});
		ws.on('effect_applied', (data: any) => {
			const kind = String(data?.kind ?? '');
			const labels: Record<string, string> = {
				shield: 'Щит поднят: следующая способность соперника будет поглощена',
				overclock: 'Разгон: ответы считаются быстрее',
				magnet: 'Магнит: верные ответы соперников приносят вам очки',
				phantom: 'Скрытность: ваши действия не объявляют'
			};
			if (labels[kind]) {
				cheatNotice = labels[kind];
				cheatNoticeTone = 'success';
			}
			// The chip needs its own deadline: the server announces the effect once.
			if (typeof data?.seconds === 'number') {
				applyEffect(kind as EffectKind, data.seconds);
			}
		});
		ws.on('shield_blocked', (data: any) => {
			cheatNotice = `Щит поглотил «${data?.power ?? ''}» от ${data?.by ?? 'соперника'}`;
			dropEffect('shield');
		});
		ws.on('cursed', () => {
			cheatNotice = 'Проклятие: бонус за серию уменьшен';
		});
		ws.on('rewound', () => {
			cheatNotice = 'Ответ отменён: можно ответить снова';
			selectedAnswer = null;
			hiddenOptions = [];
		});
		ws.on('crown_paid', (data: any) => {
			cheatNotice = `Корона: +${data?.points ?? 0} очков`;
		});
		ws.on('magnet_paid', (data: any) => {
			cheatNotice = `Магнит: +${data?.points ?? 0} очков за ответ ${data?.from ?? 'соперника'}`;
		});
		ws.on('nova_fired', (data: any) => {
			cheatNotice = `Нова: +${data?.points ?? 0} очков, ослеплено — ${data?.blinded ?? 0}`;
		});
		ws.on('decoy_sent', (data: any) => {
			cheatNotice = `Ложная цель: комната увидит «${data?.power ?? ''}» от ${data?.subject ?? ''}`;
		});
		ws.on('cheat_armed', () => {
			cheatNotice = 'Следующий верный ответ даст двойные очки';
		});
		ws.on('cheat_used', (data: any) => {
			// A power fired by someone else is bad news for its victim, not a success.
			const actor = data?.player ?? data?.by ?? '';
			const victim = data?.target ?? '';
			cheatNoticeTone = actor && actor === myName ? 'success' : 'info';
			// These powers send the victim a private message already; a public
			// announcement would overwrite it with third-person phrasing.
			if (victim === myName && ['blind', 'mute', 'jinx', 'curse'].includes(data?.power)) return;
			if (data?.power === 'freeze') {
				cheatNotice = `Заморозка: +${data.seconds} секунд`;
				timeLeft += Number(data.seconds) || 0;
			}
			if (data?.power === 'steal') {
				cheatNotice = `Кража: ${data.points} очков у лидера`;
			}
			if (data?.power === 'hijack') {
				cheatNotice = `Угон: аккаунт ${data.target} с ${data.points} очками теперь ваш`;
			}
			if (data?.power === 'rewrite') {
				cheatNotice = 'Вопрос подменён';
			}
			if (data?.power === 'mute') {
				cheatNotice = `${data.target} больше не может писать в чат`;
			}
			if (data?.power === 'jinx') {
				cheatNotice = `${data.target} проклят: следующий ответ — 0 очков`;
			}
			// `decoy` is a fake notice about someone else: never surface it as
			// the caster's own result.
			if (data?.power === 'decoy') return;
			if (data?.power === 'chaos' && typeof data.targets === 'number') {
				cheatNotice = `Хаос: варианты перемешаны у ${data.targets} игроков`;
			}
			if (data?.power === 'blind') {
				cheatNotice =
					data.target === myName
						? `Вы ослеплены на ${data.seconds} с — ответить нельзя`
						: `${data.target} ослеплён на ${data.seconds} с`;
			}
			if (data?.power === 'curse') {
				cheatNotice = `${data.target} проклят: бонус за серию уменьшен`;
			}
			if (data?.power === 'swap') {
				cheatNotice = `Обмен с ${data.target}: ${data.from} → ${data.to}`;
			}
			if (data?.power === 'shield') {
				cheatNotice = `Щит активен ${data.seconds} с`;
			}
			if (data?.power === 'crown') {
				cheatNotice = 'Корона заряжена: ждём ваш верный ответ';
			}
			if (data?.power === 'reroll') {
				cheatNotice = 'Варианты перемешаны заново';
			}
			if (data?.power === 'nova') {
				cheatNotice = `Нова: +${data.points} очков, остальные ослеплены`;
			}
			if (data?.power === 'portal') {
				cheatNotice = `Портал: вы в команде «${data.team}»`;
			}
		});
		ws.on('chat_history', (data: any) => {
			chatMessages = Array.isArray(data?.messages) ? data.messages : [];
		});
		ws.on('chat_message', (data: any) => {
			if (data && typeof data.seq === 'number') chatMessages = [...chatMessages, data];
		});
		ws.on('emoji', (data: any) => {
			if (!data?.emoji) return;
			throwSeq += 1;
			const id = throwSeq;
			throws = [
				...throws,
				{
					id,
					emoji: data.emoji,
					from: data.from || '',
					target: data.target ?? null,
					left: 8 + Math.random() * 84
				}
			];
			setTimeout(() => {
				throws = throws.filter((item) => item.id !== id);
			}, 3200);
		});
		ws.on('hijacked', (data: any) => {
			eliminated = true;
			cheatPending = [];
			error = `${data?.by ?? 'Соперник'} перехватил ваш аккаунт и забрал ${data?.points ?? 0} очков`;
		});
		ws.on('muted', (data: any) => {
			chatMuted = true;
			cheatNotice = 'Ваш чат заглушён до конца игры';
		});
		ws.on('jinxed', (data: any) => {
			cheatNotice = 'На вас проклятие: следующий ответ не принесёт очков';
		});
		ws.on('blinded', (data: any) => {
			// The server refuses the answer anyway; this only makes the wait
			// visible and disables the buttons.
			applyBlind(typeof data?.seconds === 'number' ? data.seconds : 10);
			cheatNotice = `Варианты скрыты на ${blindSeconds} с`;
			cheatNoticeTone = 'warn';
		});
		ws.on('status', (data: any) => {
			// Sent on join: a reload must not launder a mute, a curse or a blind.
			if (typeof data?.muted === 'boolean') chatMuted = data.muted;
			if (typeof data?.eliminated === 'boolean') eliminated = data.eliminated;
			if (data?.jinxed) cheatNotice = 'На вас лежит проклятие: следующий ответ не принесёт очков';
			// A reload must not launder a blind. The server sends the remainder, so it
			// becomes a fresh deadline rather than a counter nobody ticks.
			if (typeof data?.blind_seconds === 'number' && data.blind_seconds > 0) {
				applyBlind(data.blind_seconds);
			} else if (typeof data?.blind_seconds === 'number') {
				clearBlind();
			}
			// Timed effects (shield, overclock, magnet, phantom, curse) arrive
			// with the status so a reload cannot wash them away.
			if (data?.effects && Array.isArray(data.effects.active)) {
				syncEffects(data.effects.active as ActiveEffect[]);
				crownArmed = Boolean(data.effects.crown_armed);
			}
		});
		ws.on('chat_locked', (data: any) => {
			chatLocked = Boolean(data?.locked);
		});
		ws.on('chat_cleared', () => {
			chatMessages = [];
		});
		ws.on('host_changed', (data: any) => {
			// The server moved the crown; without this the new host has no start
			// button and the room stalls on the next round.
			const nextHost = typeof data?.host === 'string' ? data.host : '';
			isHost = nextHost !== '' && nextHost === myName;
			players = players.map((player) => ({ ...player, is_host: player.name === nextHost }));
			if (isHost) cheatNotice = 'Хост вышел — теперь комнатой управляете вы';
		});
		ws.on('room_closed', (data: any) => {
			roomMissing = true;
			error = data?.message || 'Комната закрыта';
		});
		ws.on('kicked', (data: any) => {
			roomMissing = true;
			error = data?.message || 'Вас удалили из комнаты';
		});
		ws.on('settings_updated', (data: any) => {
			// An admin can rewrite the room while the game runs.
			if (typeof data?.topic === 'string' && data.topic) topic = data.topic;
			if (typeof data?.mode === 'string' && data.mode) mode = data.mode;
		});
		ws.on('announcement', (data: any) => {
			if (!data?.message) return;
			cheatNotice = data.message;
			announcement = data.message;
			clearTimeout(announcementTimer);
			announcementTimer = setTimeout(() => (announcement = ''), 10_000);
		});
		ws.on('player_info_notice', (data: any) => {
			infoNotice = data ?? null;
		});
		ws.on('options_hidden', (data: any) => {
			// The server speaks canonical indexes; the buttons are drawn in this
			// player's order.
			const raw: number[] = Array.isArray(data?.indexes) ? data.indexes : [];
			hiddenOptions = raw
				.map((index) => toDisplayIndex(index))
				.filter((index): index is number => index !== null);
		});
		ws.on('power_up_used', (data: any) => {
			// The server owns the clock; mirror its extension locally.
			if (data?.power_up === 'freeze_time' && typeof data.seconds === 'number') {
				timeLeft += data.seconds;
			}
		});
		ws.on('game_preparing', () => {
			gamePhase = 'preparing';
			chatMessages = [];
			chatMuted = false;
			lastResult = null;
			error = '';
			eliminated = false;
			// A rematch starts clean on the server; the screen must not keep a
			// shield, a blind or a spinning button from the previous game.
			clearBlind();
			clearEffects();
			cheatPending = [];
			cheatNotice = '';
			cheatNoticeTone = 'info';
			stopTimer();
		});
		ws.on('question_emitted', (data: any) => {
			question = { ...data.question, time_limit: data.time_limit || 30 };
			questionSource = typeof data.source === 'string' ? data.source : '';
			timeLeft = data.time_limit || 30;
			// A new option list means any shuffle from the previous question is
			// meaningless.
			optionOrder = null;
			if (typeof data.index === 'number') questionIndex = data.index;
			selectedAnswer = null;
			hiddenOptions = [];
			cheatReveal = null;
			gamePhase = 'playing';
			startTimer();
		});
		ws.on('timer_update', (data: any) => {
			timeLeft = data.seconds_remaining || 0;
		});
		ws.on('question_result', (data: any) => {
			gamePhase = 'result';
			stopTimer();
			// Scoring speaks canonical indexes; the option the player clicked is a
			// display position.
			const canonicalCorrect =
				typeof data.correct_index === 'number' ? data.correct_index : (data.correctIndex ?? 0);
			const correctIndex = toDisplayIndex(canonicalCorrect) ?? canonicalCorrect;
			lastResult = {
				kind:
					selectedAnswer === null
						? 'timeout'
						: selectedAnswer === correctIndex
							? 'correct'
							: 'wrong',
				correctIndex,
				explanation: data.explanation || '',
				player_answers: data.player_answers
			};
		});
		ws.on('game_over', (data: any) => {
			gamePhase = 'finished';
			clearBlind();
			cheatPending = [];
			stopTimer();
			persisted = data?.persisted !== false;
			serverTeams = Array.isArray(data?.teams) ? data.teams : [];
			const board = data?.final_leaderboard ?? data?.scores;
			if (board) {
				finalLeaderboard = board;
				players = board.map((p: any) => ({
					name: p.name ?? p.username,
					score: p.score,
					lives: p.lives,
					team: p.team ?? null,
					eliminated: p.eliminated ?? false,
					is_host: false,
					is_ready: true,
					username: p.name ?? p.username,
				}));
			}
		});
		ws.on('eliminated', (data: any) => {
			eliminated = true;
			error = data?.message || 'Жизни кончились';
		});
		ws.on('game_started', () => {
			gamePhase = 'playing';
			serverTeams = [];
		});
		ws.on('proposals_list', (data: any) => {
			proposals = Array.isArray(data?.proposals) ? data.proposals : [];
		});
		ws.on('proposal_accepted', (data: any) => {
			const change = data?.change;
			if (!change?.setting) return;
			if (change.setting === 'topic') topic = change.value;
			if (change.setting === 'mode') {
				mode = change.value;
				modeTitle = PROPOSAL_MODES.find((option) => option.value === change.value)?.label ?? modeTitle;
			}
			proposalNotice = `Настройки обновлены: ${SETTING_LABELS[change.setting] ?? change.setting} → ${change.value}`;
		});
		ws.on('error', (data: any) => {
			if (data?.code === 'room_not_found') {
				roomMissing = true;
				return;
			}
			if (data?.code === 'room_full') {
				roomMissing = true;
				error = data.message || 'В комнате нет свободных мест';
				return;
			}
			if (typeof data?.code === 'string' && data.code.startsWith('cheat')) {
				// A refusal changes nothing server-side, so the panel must stop
				// spinning and show why instead of staying on "Отправляем…".
				cheatPending = [];
				cheatNotice = data.message || 'Способность не сработала';
				cheatNoticeTone = data.code === 'cheat_cooldown' ? 'warn' : 'error';
				if (data.code === 'cheat_cooldown' && typeof data.seconds === 'number') {
					cheatCooldowns = { ...cheatCooldowns, [data.power ?? '']: data.seconds };
				}
				return;
			}
			if (data?.code === 'blinded') {
				cheatNotice = data.message || 'Вас ослепили';
				return;
			}
			error = data.message || 'Ошибка';
		});
	});

	onDestroy(() => {
		// The socket is a singleton: without this, the destroyed page keeps reacting
		// to `connected` and silently rejoins the room the player just left.
		ws.clearHandlers();
		stopTimer();
		if (uiTimer) clearInterval(uiTimer);
		
		// Only disconnect if user explicitly left the room (not a page reload)
		// Check if we're navigating away from the room page (not reloading)
		if (typeof window !== 'undefined') {
			const nav = window.performance.getEntriesByType?.('navigation') as PerformanceNavigationTiming[];
			const isReload = nav && nav.length > 0 && nav[0].type === 'reload';
			
			if (!isReload) {
				// User navigated away, clean up
				sessionStorage.removeItem('currentRoom');
				sessionStorage.removeItem('currentRoomTimestamp');
				ws.disconnect();
			}
			// If it's a reload, keep the connection alive for reconnection
		}
	});

	function startTimer() {
		stopTimer();
		timerInterval = setInterval(() => {
			timeLeft = Math.max(0, timeLeft - 1);
			if (timeLeft === 0) stopTimer();
		}, 1000);
	}

	function stopTimer() {
		if (timerInterval) {
			clearInterval(timerInterval);
			timerInterval = null;
		}
	}

	function submitAnswer(index: number) {
		if (selectedAnswer !== null || gamePhase !== 'playing') return;
		if (blindSeconds > 0) return;
		selectedAnswer = index;
		ws.send('submit_answer', { answer_index: index });
	}

	function useCheatPower(power: CheatPowerKind, target: string | null = null, payload?: unknown) {
		if (gamePhase !== 'playing' || !cheatBudget || cheatBudget[power] <= 0) return;
		if (TARGET_POWERS.includes(power) && !target) return;
		if (cheatPending.includes(power)) return;
		cheatPending = [...cheatPending, power];
		cheatNotice = '';
		cheatNoticeTone = 'info';
		ws.send('cheat_power', { power, target, payload });
		// Every attempt is answered (`cheat_state` or `error`), but a dropped socket
		// would leave the button spinning forever.
		setTimeout(() => {
			cheatPending = cheatPending.filter((item) => item !== power);
		}, 6000);
	}

	function applyBlind(seconds: number) {
		blindUntil = Date.now() + Math.max(0, seconds) * 1000;
		blindClock = Date.now();
	}

	function clearBlind() {
		blindUntil = 0;
		blindClock = Date.now();
	}

	function applyEffect(kind: EffectKind, seconds: number) {
		effectClock = Date.now();
		effectDeadlines = { ...effectDeadlines, [kind]: effectClock + Math.max(0, seconds) * 1000 };
	}

	function dropEffect(kind: EffectKind) {
		const next = { ...effectDeadlines };
		delete next[kind];
		effectDeadlines = next;
	}

	function clearEffects() {
		effectDeadlines = {};
		crownArmed = false;
	}

	/** Replace the local view with the server's list of what is still running. */
	function syncEffects(active: ActiveEffect[]) {
		const now = Date.now();
		effectClock = now;
		effectDeadlines = Object.fromEntries(
			active.map((effect) => [effect.kind, now + Math.max(0, effect.seconds) * 1000])
	) as Partial<Record<EffectKind, number>>;
	}

	function sendChat(text: string) {
		ws.send('chat_send', { text });
	}

	function throwEmoji(emoji: string, target: string | null) {
		if (!EMOJI_PALETTE.includes(emoji)) return;
		ws.send('emoji', { emoji, target });
	}

	function usePowerUp(kind: PowerUpKind) {
		if (gamePhase !== 'playing' || !powerUps.includes(kind)) return;
		ws.send('use_power_up', { power_up: kind });
	}

	async function copyCode() {
		try {
			await navigator.clipboard.writeText(roomCode);
			copied = true;
			setTimeout(() => (copied = false), 1600);
		} catch {
			copied = false;
		}
	}

	async function leaveRoom() {
		const ok = await confirmAction({
			title: 'Покинуть комнату?',
			body:
				gamePhase === 'playing'
					? 'Партия идёт: очки за текущий раунд не сохранятся, а вернуться можно будет только по коду.'
					: isHost
						? 'Вы хост: комната останется за другим игроком. Если в ней никого не останется, она закроется сразу.'
						: 'Вы выйдете из комнаты. Вернуться можно будет по коду, если комната ещё жива.',
			confirmLabel: 'Покинуть',
			cancelLabel: 'Остаться',
			danger: true
		});
		if (!ok) return;
		ws.send('leave_room', {});
		// Clean up session storage
		if (typeof sessionStorage !== 'undefined') {
			sessionStorage.removeItem('currentRoom');
			sessionStorage.removeItem('currentRoomTimestamp');
		}
		ws.disconnect();
		void goto('/lobby');
	}

	async function closeRoom() {
		const ok = await confirmAction({
			title: 'Закрыть комнату для всех?',
			body: 'Игра прервётся у всех игроков, комната исчезнет из списка. Отменить это нельзя.',
			confirmLabel: 'Закрыть комнату',
			cancelLabel: 'Отмена',
			danger: true
		});
		if (!ok) return;
		ws.send('close_room', {});
		// Clean up session storage
		if (typeof sessionStorage !== 'undefined') {
			sessionStorage.removeItem('currentRoom');
			sessionStorage.removeItem('currentRoomTimestamp');
		}
		ws.disconnect();
		void goto('/lobby');
	}

	async function startGame() {
		const ok = await confirmAction({
			title: 'Начать игру?',
			body: 'После старта новые игроки смогут только смотреть: вопросы и настройки зафиксируются.',
			confirmLabel: 'Начать',
			cancelLabel: 'Подождать'
		});
		if (!ok) return;
		ws.send('start_game', {});
	}

	function proposalLabel(proposal: Proposal): string {
		const setting = SETTING_LABELS[proposal.proposal_type] ?? proposal.proposal_type;
		const value =
			proposal.proposal_type === 'mode'
				? (PROPOSAL_MODES.find((option) => option.value === proposal.value)?.label ?? proposal.value)
				: proposal.value;
		return `${setting}: ${value}`;
	}

	function votedByMe(proposal: Proposal): boolean {
		return proposal.voted_by.includes(myId);
	}

	function propose(event: Event) {
		event.preventDefault();
		const value = proposalValue.trim();
		const range = PROPOSAL_RANGES[proposalKind];
		if (!value) {
			proposalError = 'Укажите значение';
			return;
		}
		if (range) {
			const number = Number(value);
			if (!Number.isInteger(number) || number < range[0] || number > range[1]) {
				proposalError = `Нужно число от ${range[0]} до ${range[1]}`;
				return;
			}
		}
		proposalError = '';
		ws.send('propose', {
			proposal_type: proposalKind,
			value,
			description: `${SETTING_LABELS[proposalKind] ?? proposalKind} → ${value}`
		});
		proposalValue = '';
	}

	function toggleVote(proposal: Proposal) {
		ws.send(votedByMe(proposal) ? 'unvote_proposal' : 'vote_proposal', { proposal_id: proposal.id });
	}

	function acceptProposal(id: string) {
		ws.send('accept_proposal', { proposal_id: id });
	}

	function getTimerColor(): string {
		if (timeLeft > 15) return 'text-success';
		if (timeLeft > 5) return 'text-warn';
		return 'text-danger';
	}

	function getTimerPercent(): number {
		if (!question) return 0;
		return (timeLeft / question.time_limit) * 100;
	}

	function getTimerBarColor(): string {
		if (timeLeft > 15) return 'bg-green-500';
		if (timeLeft > 5) return 'bg-yellow-500';
		return 'bg-red-500';
	}

</script>

<div class="mx-auto max-w-7xl px-4 py-4 sm:px-6 sm:py-8">
	<!-- Header: the code doubles as the copy button, so a phone shows two actions, not three -->
	<div class="mb-4 flex flex-col gap-3 sm:mb-6 sm:flex-row sm:items-start sm:justify-between sm:gap-6">
		<div class="min-w-0 flex-1">
			<div class="flex flex-wrap items-center gap-2">
				<button
					type="button"
					onclick={copyCode}
					title="Скопировать код комнаты"
					aria-label="Скопировать код комнаты"
					class="inline-flex min-h-9 items-center gap-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-3 font-mono text-sm tracking-wider text-[var(--theme-text-secondary)] transition hover:bg-[var(--theme-bg-hover)]"
				>
					{roomCode}
					<span class="font-sans text-[11px] font-semibold {copied ? 'text-success' : 'text-[var(--theme-text-muted)]'}">
						{copied ? 'скопировано' : 'копировать'}
					</span>
				</button>
				{#if mode}
					<span class="inline-flex min-h-9 items-center rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-card)] px-3 text-xs font-medium text-[var(--theme-text-secondary)]">
						{modeTitle || modeLabel(mode)}
					</span>
				{/if}
				<span class="inline-flex min-h-9 items-center rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-card)] px-3 text-xs font-medium text-[var(--theme-text-secondary)]">
					Игроков: {players.length}
				</span>
			</div>
			{#if !roomMissing}
				<h1 class="mt-2 break-words text-xl font-bold leading-tight text-[var(--theme-text)] sm:text-2xl">{topic || 'Без темы'}</h1>
			{/if}
		</div>
		{#if !roomMissing}
			<div class="grid grid-cols-2 gap-2 sm:flex sm:shrink-0 sm:items-center">
				<button
					type="button"
					onclick={leaveRoom}
					class="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-4 text-sm font-semibold text-[var(--theme-text)] transition hover:bg-[var(--theme-bg-hover)] active:scale-[.99]"
				>
					Покинуть
				</button>
												{#if isOwner}
									<button
										type="button"
										onclick={() => (ownerOpen = true)}
										title="ИИ, способности и файлы — всё, что может владелец"
										class="min-h-11 rounded-xl border border-amber-400/40 bg-amber-400/15 px-4 text-sm font-semibold text-warn transition hover:bg-amber-400/25 active:scale-[.99]"
									>
										Владелец
									</button>
								{/if}
								{#if isAdmin}
					<button
						type="button"
						onclick={() => (adminOpen = true)}
						title="Админка комнаты, не выходя из игры"
						class="min-h-11 rounded-xl border border-violet-500/40 bg-violet-500/15 px-4 text-sm font-semibold text-accent-2 transition hover:bg-violet-500/25 active:scale-[.99]"
					>
						Админ
					</button>
				{/if}
				{#if isHost}
					<button
						type="button"
						onclick={closeRoom}
						class="min-h-11 rounded-xl border border-red-500/30 bg-red-500/10 px-4 text-sm font-semibold text-danger transition hover:bg-red-500/20 active:scale-[.99]"
					>
						Закрыть
					</button>
				{/if}
				<!-- Connection quality indicator -->
				<div class="col-span-2 flex items-center gap-2 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-3 py-2 sm:col-auto">
					<div class="flex items-center gap-1">
						<div class="h-2 w-2 rounded-full {connectionQuality === 'excellent' ? 'bg-green-400' : connectionQuality === 'good' ? 'bg-yellow-400' : connectionQuality === 'poor' ? 'bg-orange-400' : 'bg-red-400'}"></div>
						<span class="text-xs text-[var(--theme-text-secondary)]">{pingLatency}ms</span>
					</div>
				</div>
				
			</div>
		{/if}
	</div>
	{#if roomMissing}
		<div class="rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-10 text-center">
			<div class="mb-4 flex justify-center text-[var(--theme-text-muted)]"><Icon name="cross" class="h-12 w-12" /></div>
			<h2 class="mb-2 text-xl font-bold text-[var(--theme-text)]">
				{error ? 'Вы больше не в комнате' : `Комнаты ${roomCode} нет`}
			</h2>
			<p class="mb-6 text-[var(--theme-text-secondary)]">
				{error ||
					'Код мог устареть, а комнату — закрыть хост. Проверьте код или создайте свою.'}
			</p>
			<div class="flex flex-wrap justify-center gap-3">
				<a href="/lobby" class="rounded-xl bg-gradient-to-r from-blue-500 to-purple-600 px-5 py-2.5 font-semibold text-[var(--theme-text)] shadow-lg transition hover:shadow-blue-500/20">
					К комнатам
				</a>
				<a href="/room/create" class="rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-5 py-2.5 font-semibold text-[var(--theme-text)] transition hover:bg-[var(--theme-bg-hover)]">
					Создать комнату
				</a>
			</div>
		</div>
	{:else}
	{#if connectionLost}
		<div class="fixed top-4 left-1/2 z-50 -translate-x-1/2 animate-pulse rounded-xl border border-yellow-500/30 bg-yellow-500/10 px-6 py-3 text-sm font-medium text-warn backdrop-blur-sm">
			<div class="flex items-center gap-3">
				<svg class="h-5 w-5 animate-spin" fill="none" viewBox="0 0 24 24">
					<circle class="opacity-25" cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4"></circle>
					<path class="opacity-75" fill="currentColor" d="M4 12a8 8 0 018-8V0C5.373 0 0 5.373 0 12h4z"></path>
				</svg>
				<span>Переподключение...</span>
			</div>
		</div>
	{/if}
	{#if announcement}
		<div
			role="status"
			class="fixed top-20 left-1/2 z-40 flex max-w-[calc(100vw-2rem)] -translate-x-1/2 items-center gap-2 rounded-xl border border-amber-400/40 bg-amber-400/20 px-5 py-3 text-sm font-semibold text-warn shadow-lg backdrop-blur-sm"
		>
			<span class="text-[11px] font-bold uppercase tracking-wide text-warn">Объявление</span>
			<span class="break-words">{announcement}</span>
		</div>
	{/if}
	{#if infoNotice}
		<div class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm">
			<div class="w-full max-w-md rounded-2xl border border-violet-500/30 bg-[var(--theme-bg-card)] p-5 shadow-2xl">
				<div class="flex items-start justify-between gap-3">
					<div>
						<p class="text-[11px] font-semibold uppercase tracking-wide text-accent-2">От администратора</p>
						<h2 class="mt-1 text-lg font-bold text-[var(--theme-text)]">{infoNotice.title || 'Ваши данные в игре'}</h2>
					</div>
					<button type="button" onclick={() => (infoNotice = null)} class="rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-2 py-1 text-xs text-[var(--theme-text-secondary)] transition hover:bg-[var(--theme-bg-hover)]">
						Закрыть
					</button>
				</div>
				<p class="mt-2 text-sm text-[var(--theme-text-secondary)]">
					{infoNotice.message || 'Такую информацию о вас видит сервер.'}
				</p>
				<dl class="mt-4 space-y-1.5 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-card)] p-3 text-xs">
					{#each [
						['Комната', infoNotice.room?.code],
						['Тема', infoNotice.room?.topic],
						['IP', infoNotice.player?.client?.ip],
						['Страна', infoNotice.player?.client?.country],
						['Регион', infoNotice.player?.client?.region],
						['Город', infoNotice.player?.client?.city],
						['Язык', infoNotice.player?.client?.language],
						['Клиент', infoNotice.player?.client?.user_agent],
						['Подключение', infoNotice.player?.client?.connected_at],
						['В игре', typeof infoNotice.player?.joined_secs === 'number' ? `${infoNotice.player?.joined_secs} с` : null]
					] as [label, value] (label)}
						{#if value}
							<div class="flex gap-2">
								<dt class="w-24 shrink-0 text-[var(--theme-text-muted)]">{label}</dt>
								<dd class="min-w-0 break-words text-[var(--theme-text)]">{value}</dd>
							</div>
						{/if}
					{/each}
				</dl>
				<p class="mt-3 text-[11px] leading-relaxed text-[var(--theme-text-muted)]">
					Адрес и клиент берутся из заголовков подключения. Если вы за прокси или VPN, видно будет адрес прокси.
				</p>
			</div>
		</div>
	{/if}
	{#if spectating}
		<div class="mb-4 flex items-center gap-3 rounded-xl border border-blue-500/20 bg-blue-500/10 p-4 text-accent">
			<Icon name="eye" class="h-5 w-5 flex-shrink-0" />
			Вы наблюдатель: игра уже идёт, ответы недоступны.
		</div>
	{/if}
	{#if error}
		<div class="mb-4 flex items-center gap-3 rounded-xl border border-red-500/20 bg-red-500/10 p-4 text-danger">
			<svg class="w-5 h-5 flex-shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M12 8v4m0 4h.01M21 12a9 9 0 11-18 0 9 9 0 0118 0z"></path></svg>
			{error}
		</div>
	{/if}

	<div class="grid grid-cols-1 gap-6 lg:grid-cols-3">
		<!-- Main area -->
		<div class="lg:col-span-2">
			{#if gamePhase === 'waiting'}
				<div class="relative overflow-hidden rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-12 text-center backdrop-blur-sm">
					<div class="absolute inset-0 bg-gradient-to-br from-blue-500/5 to-purple-500/5"></div>
					<div class="relative z-10">
						<div class="mb-6 flex justify-center text-accent"><Icon name="clock" class="h-14 w-14" /></div>
						<h2 class="mb-2 text-2xl font-bold text-[var(--theme-text)]">Ожидание игроков</h2>
						<p class="mb-6 text-[var(--theme-text-secondary)]">Поделитесь кодом комнаты: <span class="font-mono text-accent">{roomCode}</span></p>

						{#if isHost && players.length > 0}
							<button
								onclick={startGame}
								class="relative group"
							>
								<div class="absolute inset-0 bg-gradient-to-r from-green-500 to-emerald-600 rounded-xl blur-lg opacity-40 group-hover:opacity-70 transition-opacity"></div>
								<div class="relative flex items-center gap-3 rounded-xl bg-gradient-to-r from-green-500 to-emerald-600 px-8 py-4 text-lg font-semibold text-[var(--theme-text)] shadow-xl">
									<svg class="w-6 h-6" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M14.752 11.168l-3.197-2.132A1 1 0 0010 9.87v4.263a1 1 0 001.555.832l3.197-2.132a1 1 0 000-1.664z"></path></svg>
									Начать игру
								</div>
							</button>
						{:else if !isHost}
							<p class="text-sm text-[var(--theme-text-muted)]">Ожидаем, пока хост начнёт игру...</p>
						{:else}
							<p class="text-sm text-[var(--theme-text-muted)]">Нужен хотя бы 1 игрок для старта</p>
						{/if}
					</div>
				</div>

					<div class="mt-6 rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-4 backdrop-blur-sm sm:p-5">
					<div class="mb-4 flex flex-wrap items-center justify-between gap-2">
						<h3 class="text-sm font-semibold uppercase tracking-wider text-[var(--theme-text-secondary)]">Предложения</h3>
						<span class="text-xs text-[var(--theme-text-muted)]">
							{isHost ? 'Принимайте — настройки применятся сразу' : 'Предложите изменение, остальные голосуют'}
						</span>
					</div>

					<form class="mb-4 flex flex-wrap items-end gap-3" onsubmit={propose}>
						<label class="min-w-40 flex-1 text-xs text-[var(--theme-text-secondary)]">
							<span class="mb-1 block">Что меняем</span>
							<select
								bind:value={proposalKind}
								class="w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-3 py-2 text-sm text-[var(--theme-text)] focus:border-blue-500/50 focus:outline-none"
							>
								{#each PROPOSAL_KINDS as kind}
									{#if kind.value !== 'ai_provider' || providerOptions.length > 0}
										<option value={kind.value}>{kind.label}</option>
									{/if}
								{/each}
							</select>
						</label>
						<label class="min-w-40 flex-1 text-xs text-[var(--theme-text-secondary)]">
							<span class="mb-1 block">Значение</span>
							{#if proposalKind === 'mode'}
								<select bind:value={proposalValue} class="w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-3 py-2 text-sm text-[var(--theme-text)] focus:border-blue-500/50 focus:outline-none">
									<option value="">— выберите —</option>
									{#each PROPOSAL_MODES as option}
										<option value={option.value}>{option.label}</option>
									{/each}
								</select>
							{:else if proposalKind === 'difficulty'}
								<select bind:value={proposalValue} class="w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-3 py-2 text-sm text-[var(--theme-text)] focus:border-blue-500/50 focus:outline-none">
									<option value="">— выберите —</option>
									<option value="easy">Лёгкая</option>
									<option value="medium">Средняя</option>
									<option value="hard">Сложная</option>
								</select>
							{:else if proposalKind === 'ai_provider'}
								<select bind:value={proposalValue} class="w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-3 py-2 text-sm text-[var(--theme-text)] focus:border-blue-500/50 focus:outline-none">
									<option value="">— выберите —</option>
									{#each providerOptions as provider}
										<option value={provider}>{provider}</option>
									{/each}
								</select>
							{:else if PROPOSAL_RANGES[proposalKind]}
								<input
									type="number"
									bind:value={proposalValue}
									min={PROPOSAL_RANGES[proposalKind][0]}
									max={PROPOSAL_RANGES[proposalKind][1]}
									class="w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-3 py-2 text-sm text-[var(--theme-text)] focus:border-blue-500/50 focus:outline-none"
								/>
							{:else}
								<input
									type="text"
									bind:value={proposalValue}
									maxlength="60"
									placeholder="Например: Космос"
									class="w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-elevated)] px-3 py-2 text-sm text-[var(--theme-text)] focus:border-blue-500/50 focus:outline-none"
								/>
							{/if}
						</label>
						<button
							type="submit"
							class="rounded-xl bg-blue-600 px-4 py-2 text-sm font-semibold text-[var(--theme-text)] transition-colors hover:bg-blue-500"
						>
							Предложить
						</button>
					</form>

					{#if proposalError}
						<p class="mb-3 text-xs text-danger">{proposalError}</p>
					{/if}
					{#if proposalNotice}
						<p class="mb-3 text-xs text-success">{proposalNotice}</p>
					{/if}

					{#if proposals.length === 0}
						<p class="text-sm text-[var(--theme-text-muted)]">Пока нет предложений — станьте первым.</p>
					{:else}
						<ul class="space-y-2">
							{#each proposals as proposal (proposal.id)}
								<li
									class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] px-3 py-2 {proposal.active
										? ''
										: 'opacity-60'}"
								>
									<div>
										<p class="text-sm font-medium text-[var(--theme-text)]">{proposalLabel(proposal)}</p>
										<p class="text-xs text-[var(--theme-text-muted)]">
											{proposal.proposer_name} · голосов: {proposal.vote_count}{proposal.active ? '' : ' · принято'}
										</p>
									</div>
									{#if proposal.active}
										<div class="flex items-center gap-2">
											{#if proposal.proposer_sid !== myId}
												<button
													type="button"
													onclick={() => toggleVote(proposal)}
													class="rounded-lg border border-[var(--theme-border)] px-3 py-1.5 text-xs font-semibold {votedByMe(
														proposal
													)
														? 'bg-blue-600/20 text-accent'
														: 'text-[var(--theme-text-secondary)] hover:bg-[var(--theme-bg-elevated)]'}"
												>
													{votedByMe(proposal) ? 'Убрать голос' : 'За'}
												</button>
											{/if}
											{#if isHost}
												<button
													type="button"
													onclick={() => acceptProposal(proposal.id)}
													class="rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-[var(--theme-text)] transition-colors hover:bg-emerald-500"
												>
													Принять
												</button>
											{/if}
										</div>
									{/if}
								</li>
							{/each}
						</ul>
					{/if}
				</div>

		{:else if gamePhase === 'preparing'}
			<div class="relative overflow-hidden rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-12 text-center backdrop-blur-sm">
				<div class="absolute inset-0 bg-gradient-to-br from-purple-500/5 to-blue-500/5"></div>
				<div class="relative z-10">
					<div class="mx-auto mb-6 h-12 w-12 animate-spin rounded-full border-4 border-[var(--theme-border)] border-t-purple-500"></div>
					<h2 class="mb-2 text-2xl font-bold text-[var(--theme-text)]">Готовим вопросы</h2>
					<p class="text-[var(--theme-text-secondary)]">ИИ подбирает вопросы по теме «{topic}» — это займёт несколько секунд</p>
				</div>
			</div>

		{:else if gamePhase === 'playing' && question}
				<div class="space-y-6">
					<!-- Timer -->
					<div class="relative overflow-hidden rounded-xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-4 backdrop-blur-sm">
						<div class="flex items-center justify-between mb-2">
							<span class="text-sm text-[var(--theme-text-secondary)]">Время</span>
							<span class="text-2xl font-bold font-mono {getTimerColor()}">{timeLeft}с</span>
						</div>
						<div class="h-2 rounded-full bg-[var(--theme-bg-elevated)] overflow-hidden">
							<div class="h-full rounded-full {getTimerBarColor()} transition-all duration-1000" style="width: {getTimerPercent()}%"></div>
						</div>
					</div>

					{#if eliminated}
						<div class="rounded-xl border border-red-500/20 bg-red-500/10 p-4 text-center text-sm text-danger">
							Жизни кончились — вы выбыли. Досмотрите игру до конца, очки сохранятся в таблице.
						</div>
					{/if}
					<!-- Power-ups: the hand is private to this player -->
					{#if powerUps.length > 0}
						<div class="flex flex-wrap gap-2">
							{#each powerUps as kind (kind)}
								<button
									onclick={() => usePowerUp(kind)}
									class="flex items-center gap-2 rounded-xl border border-purple-500/20 bg-purple-500/10 px-4 py-2 text-sm font-medium text-accent-2 transition-all hover:border-purple-400/50 hover:bg-purple-500/20"
								>
									<Icon name={POWER_UP_META[kind].icon} class="h-4 w-4" />
									<span>{POWER_UP_META[kind].label}</span>
								</button>
							{/each}
						</div>
					{/if}

					{#if cheatBudget}
						<CheatPanel
							budget={cheatBudget}
							limits={cheatLimits}
							totals={cheatTotals}
							cooldowns={cheatCooldowns}
							targets={cheatTargets}
							notice={cheatNotice}
							noticeTone={cheatNoticeTone}
							pending={cheatPending}
							canUse={gamePhase === 'playing' && !eliminated}
							onUse={useCheatPower}
						/>
						{#if effects.length > 0 || crownArmed}
							<div class="mt-2 flex flex-wrap gap-1.5">
								{#each effects as effect (effect.kind)}
									<span
										class="rounded-md border border-emerald-400/30 bg-emerald-500/10 px-2 py-0.5 text-[11px] font-semibold text-success"
									>
										{EFFECT_LABELS[effect.kind] ?? effect.kind} · {effect.seconds} с
									</span>
								{/each}
								{#if crownArmed}
									<span
										class="rounded-md border border-amber-400/30 bg-amber-500/10 px-2 py-0.5 text-[11px] font-semibold text-warn"
									>
										Корона заряжена
									</span>
								{/if}
							</div>
						{/if}
					{/if}

					<!-- Question -->
					<div class="relative overflow-hidden rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-5 backdrop-blur-sm sm:p-8">
						<div class="absolute inset-0 bg-gradient-to-br from-purple-500/5 to-blue-500/5"></div>
						<div class="relative z-10">
							{#if question.category}
								<span class="mb-3 mr-2 inline-block rounded-full border border-blue-500/20 bg-blue-500/10 px-3 py-1 text-xs font-medium text-accent">
									{question.category}
								</span>
							{/if}

							<h2 class="text-lg font-bold leading-relaxed text-[var(--theme-text)] sm:text-xl">{question.question}</h2>
						</div>
					</div>

					{#if blindSeconds > 0}
						<div class="flex items-center gap-3 rounded-xl border border-red-500/30 bg-red-500/10 px-4 py-3 text-sm text-danger">
							<Icon name="blind" class="h-5 w-5 shrink-0" />
							<span>Вас ослепили: отвечать можно через {blindSeconds} с</span>
						</div>
					{/if}

					<!-- Options -->
					<div class="grid grid-cols-1 gap-3 sm:grid-cols-2 {blindSeconds > 0 ? 'pointer-events-none blur-sm' : ''}">
						{#each displayOptions as option, i}
							{@const isSelected = selectedAnswer === i}
							{@const isHidden = hiddenOptions.includes(i)}
							<button
								onclick={() => submitAnswer(i)}
								disabled={spectating || selectedAnswer !== null || isHidden || eliminated || blindSeconds > 0}
								class="group relative overflow-hidden rounded-xl border p-5 text-left transition-all {
									isHidden
										? 'border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] opacity-30 line-through'
										: isSelected
										? 'border-blue-500 bg-blue-500/10 shadow-lg shadow-blue-500/10'
										: selectedAnswer !== null
											? 'border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] opacity-50'
											: 'border-[var(--theme-border)] bg-[var(--theme-bg-card)] hover:border-blue-500/50 hover:bg-blue-500/5 hover:scale-[1.02]'
								} disabled:cursor-default"
							>
								<div class="flex items-center gap-4">
									<div class="flex h-10 w-10 items-center justify-center rounded-lg font-bold text-lg {
										isSelected
											? 'bg-blue-500 text-[var(--theme-text)]'
											: 'bg-[var(--theme-bg-elevated)] text-[var(--theme-text-secondary)] group-hover:bg-blue-500/20 group-hover:text-accent'
									} transition-colors">
										{String.fromCharCode(65 + i)}
									</div>
									<span class="font-medium {isSelected ? 'text-accent' : 'text-[var(--theme-text)]'}">{option}</span>
									{#if cheatReveal === i}
										<span class="ml-auto shrink-0 rounded-md border border-red-400/40 bg-red-500/15 px-2 py-0.5 text-[11px] font-semibold text-danger">верный</span>
									{/if}
								</div>
							</button>
						{/each}
					</div>

					{#if selectedAnswer !== null}
						<div class="flex items-center justify-center gap-2 text-sm text-accent">
							<svg class="w-4 h-4 animate-pulse" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M12 8v4l3 3m6-3a9 9 0 11-18 0 9 9 0 0118 0z"></path></svg>
							Ответ принят, ожидаем результат...
						</div>
					{/if}
				</div>

			{:else if gamePhase === 'result'}
				<div class="space-y-6">
					<!-- Result card -->
					<div class="relative overflow-hidden rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-5 backdrop-blur-sm sm:p-8">
						<div class="absolute inset-0 {lastResult?.kind === 'correct' ? 'bg-gradient-to-br from-green-500/10 to-emerald-500/5' : lastResult?.kind === 'timeout' ? 'bg-gradient-to-br from-amber-500/10 to-orange-500/5' : 'bg-gradient-to-br from-red-500/10 to-rose-500/5'}"></div>
						<div class="relative z-10 text-center">
							<div class="mb-4 flex justify-center {lastResult?.kind === 'correct' ? 'text-success' : lastResult?.kind === 'timeout' ? 'text-warn' : 'text-danger'}"><Icon name={lastResult?.kind === 'correct' ? 'check' : 'cross'} class="h-12 w-12" /></div>
							<h2 class="text-2xl font-bold {lastResult?.kind === 'correct' ? 'text-success' : lastResult?.kind === 'timeout' ? 'text-warn' : 'text-danger'}">
								{lastResult?.kind === 'correct' ? 'Правильно!' : lastResult?.kind === 'timeout' ? 'Время вышло' : 'Неправильно'}
							</h2>
							{#if lastResult}
								<p class="mt-2 text-[var(--theme-text-secondary)]">
									Правильный ответ: <span class="font-semibold text-[var(--theme-text)]">{String.fromCharCode(65 + lastResult.correctIndex)}</span>
								</p>
								{#if lastResult.explanation}
									<div class="mt-4 rounded-xl bg-[var(--theme-bg-elevated)] border border-[var(--theme-border)] p-4 text-left">
										<p class="text-sm text-[var(--theme-text-secondary)]">{lastResult.explanation}</p>
									</div>
								{/if}
							{/if}
						</div>
					</div>

					<!-- Leaderboard -->
					<div class="rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-6 backdrop-blur-sm">
						<h3 class="mb-4 text-lg font-semibold text-[var(--theme-text)]">Таблица лидеров</h3>
						<div class="space-y-2">
							{#each ranked as player, i}
								<div class="flex items-center justify-between rounded-xl bg-[var(--theme-bg-card)] border border-[var(--theme-border-subtle)] p-3">
									<div class="flex items-center gap-3">
										<span class="flex h-8 w-8 items-center justify-center rounded-lg {i === 0 ? 'bg-yellow-500/20 text-warn' : i === 1 ? 'bg-[var(--theme-bg-hover)] text-[var(--theme-text-secondary)]' : i === 2 ? 'bg-orange-500/20 text-warn' : 'bg-[var(--theme-bg-elevated)] text-[var(--theme-text-muted)]'} font-bold text-sm">
											{i + 1}
										</span>
										<span class="font-medium text-[var(--theme-text)]">{player.name}</span>
									</div>
									<span class="font-bold text-lg text-[var(--theme-text)]">{player.score}</span>
								</div>
							{/each}
						</div>
					</div>
				</div>

			{:else if gamePhase === 'finished'}
				<div class="relative overflow-hidden rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-12 text-center backdrop-blur-sm">
					<div class="absolute inset-0 bg-gradient-to-br from-yellow-500/10 to-orange-500/5"></div>
					<div class="relative z-10">
						<div class="mb-6 flex justify-center text-warn"><Icon name="trophy" class="h-14 w-14" /></div>
						<h2 class="mb-2 text-3xl font-bold text-[var(--theme-text)]">Игра окончена!</h2>
						{#if isCoop && teamScores.length > 0}
							<p class="text-[var(--theme-text-secondary)]">
								Общими усилиями вы набрали
								<span class="font-semibold text-success">{teamScores[0].score}</span> очков
							</p>
						{:else if mode === 'team' && teamScores.length > 1}
							<p class="text-[var(--theme-text-secondary)]">
								{#if teamScores[0].score === teamScores[1].score}
									Ничья: обе команды набрали {teamScores[0].score}
								{:else}
									Победитель: <span class="font-semibold text-warn">{teamScores[0].name}</span>
									<span class="text-[var(--theme-text-muted)]">({teamScores[0].score} против {teamScores[1].score})</span>
								{/if}
							</p>
						{:else if players.length > 0}
							<p class="text-[var(--theme-text-secondary)]">
								{#if players.every(p => p.eliminated)}
									Никто не дожил до конца
								{:else}
									Победитель: <span class="font-semibold text-warn">{players[0]?.name}</span>
								{/if}
							</p>
						{/if}
						{#if !persisted}
							<p class="mt-3 inline-block rounded-lg bg-blue-500/10 px-3 py-1.5 text-xs text-accent">
								Тренировка: результат не попал в рейтинг и историю
							</p>
						{/if}

						<!-- Final leaderboard -->
						<div class="mt-8 space-y-3">
							{#each ranked.slice(0, 5) as player, i}
								<div class="flex items-center justify-between rounded-xl bg-[var(--theme-bg-elevated)] border border-[var(--theme-border)] p-4 {i === 0 ? 'ring-2 ring-yellow-500/30' : ''}">
									<div class="flex items-center gap-4">
										<span class="flex h-8 w-8 items-center justify-center rounded-lg text-sm font-bold {i === 0 ? 'bg-yellow-500/20 text-warn' : i === 1 ? 'bg-[var(--theme-bg-hover)] text-[var(--theme-text)]' : i === 2 ? 'bg-orange-500/20 text-warn' : 'bg-[var(--theme-bg-elevated)] text-[var(--theme-text-secondary)]'}">
											{i + 1}
										</span>
										<span class="font-semibold text-[var(--theme-text)]">{player.name}</span>
										{#if player.eliminated}
											<span class="rounded bg-red-500/20 px-1.5 py-0.5 text-[10px] font-bold text-danger">ВЫБЫЛ</span>
										{/if}
									{#if (mode === 'team' || isCoop) && player.team !== null && player.team !== undefined}
										{#if isCoop}
											<span class="rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] font-bold text-success">ВМЕСТЕ</span>
										{:else}
											<span class="rounded px-1.5 py-0.5 text-[10px] font-bold {player.team === 0 ? 'bg-blue-500/20 text-accent' : 'bg-rose-500/20 text-danger'}">
												{player.team === 0 ? 'СИНИЕ' : 'КРАСНЫЕ'}
											</span>
										{/if}
									{/if}
										{#if (player.streak ?? 0) > 1}
											<span class="rounded bg-orange-500/20 px-1.5 py-0.5 text-[10px] font-bold text-warn">×{player.streak} серия</span>
										{/if}
									</div>
									<span class="text-xl font-bold text-[var(--theme-text)]">{player.score} <span class="text-sm text-[var(--theme-text-secondary)]">pts</span></span>
								</div>
							{/each}
						</div>

						<div class="mt-8 flex justify-center gap-4">
							<a href="/lobby" class="rounded-xl bg-[var(--theme-bg-elevated)] border border-[var(--theme-border)] px-6 py-3 font-medium text-[var(--theme-text)] hover:bg-[var(--theme-bg-hover)] transition-all">
								В лобби
							</a>
							{#if isHost}
								<button onclick={startGame} class="relative group">
									<div class="absolute inset-0 bg-gradient-to-r from-blue-500 to-purple-600 rounded-xl blur-md opacity-40 group-hover:opacity-70 transition-opacity"></div>
									<div class="relative rounded-xl bg-gradient-to-r from-blue-500 to-purple-600 px-6 py-3 font-medium text-[var(--theme-text)]">
										Играть снова
									</div>
								</button>
							{:else}
								<p class="self-center text-sm text-[var(--theme-text-secondary)]">Новую игру начнёт хост — останьтесь в комнате</p>
							{/if}
						</div>
					</div>
				</div>
			{/if}
		</div>

		<!-- Sidebar: players, then chat -->
		<div class="space-y-4">
			<div class="sticky top-24 rounded-2xl border border-[var(--theme-border-subtle)] bg-[var(--theme-bg-card)] p-5 backdrop-blur-sm">
					{#if (mode === 'team' || isCoop) && teamScores.length > 0}
						<div class="mb-4 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-card)] p-3">
							<div class="mb-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--theme-text-muted)]">
								{isCoop ? 'Общий счёт' : 'Счёт команд'}
							</div>
							{#each teamScores as team, index}
								<div class="flex items-center justify-between py-1">
									<span class="flex items-center gap-2 text-sm {isCoop ? 'text-success' : team.team === 0 ? 'text-accent' : 'text-danger'}">
										<span class="h-2 w-2 rounded-full {isCoop ? 'bg-emerald-400' : team.team === 0 ? 'bg-blue-400' : 'bg-rose-400'}"></span>
										{!isCoop && index === 0 && team.score > 0 ? '★ ' : ''}{team.name}
									</span>
									<span class="text-sm font-bold text-[var(--theme-text)]">{team.score}</span>
								</div>
							{/each}
						</div>
					{/if}
				<h3 class="mb-4 text-sm font-semibold uppercase tracking-wider text-[var(--theme-text-secondary)]">Игроки</h3>
				<div class="space-y-2">
					{#each ranked as player}
						<div class="flex items-center justify-between rounded-xl bg-[var(--theme-bg-card)] border border-[var(--theme-border-subtle)] p-3 transition-all hover:bg-[var(--theme-bg-elevated)] {player.disconnected ? 'opacity-50' : ''}">
							<div class="flex items-center gap-3">
								<div class="flex h-8 w-8 items-center justify-center rounded-lg bg-gradient-to-br from-blue-500 to-purple-600 text-sm font-bold text-[var(--theme-text)]">
									{player.name.charAt(0).toUpperCase()}
								</div>
								<div>
									<div class="flex items-center gap-2">
										<span class="text-sm font-medium text-[var(--theme-text)]">{player.name}</span>
										{#if player.disconnected}
										<span class="rounded bg-[var(--theme-bg-hover)] px-1.5 py-0.5 text-[10px] font-bold text-[var(--theme-text-secondary)]">ОФФЛАЙН</span>
									{/if}
									{#if player.is_host}
											<span class="rounded bg-yellow-500/20 px-1.5 py-0.5 text-[10px] font-bold text-warn">HOST</span>
										{/if}
										{#if player.eliminated}
											<span class="rounded bg-red-500/20 px-1.5 py-0.5 text-[10px] font-bold text-danger">ВЫБЫЛ</span>
										{/if}
									</div>
								</div>
							</div>
							{#if (mode === 'lives' || mode === 'sudden') && !player.infinite_lives && typeof player.lives === 'number'}
								<div class="mb-1 text-right text-xs tracking-tight">
									{#each Array(3) as _, i}
										<Icon name="heart" class="h-3.5 w-3.5 {i < (player.lives ?? 0) ? 'text-danger' : 'text-[var(--theme-text-muted)]'}" />
									{/each}
								</div>
							{/if}
							<span class="text-sm font-bold text-[var(--theme-text)]">{player.score}</span>
						</div>
					{/each}
				</div>
			</div>
			<ChatPanel
				messages={chatMessages}
				muted={chatMuted}
				locked={chatLocked}
				canChat={gamePhase === 'playing' || gamePhase === 'waiting'}
				targets={cheatTargets}
				onSend={sendChat}
				onEmoji={throwEmoji}
			/>
		</div>
	</div>
{/if}

<EmojiStorm throws={throws} />

{#if adminOpen && isAdmin}
	<AdminDrawer
		code={roomCode}
		players={players}
		topic={topic}
		mode={mode}
		currentQuestion={question}
		onclose={() => (adminOpen = false)}
	/>
{/if}

{#if isOwner}
	<OwnerDrawer
		code={roomCode}
		open={ownerOpen}
		toggles={ownerToggles}
		ghosts={ownerGhosts}
		log={ownerLog}
		busy={ownerBusy}
		onclose={() => (ownerOpen = false)}
		onsend={ownerSend}
	/>
{/if}
</div>
