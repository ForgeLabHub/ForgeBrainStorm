/** Types and constants shared by the in-room chat and emoji UI. */

export type ChatMessage = {
	seq: number;
	from: string;
	text: string;
	kind: 'text' | 'emoji';
};

/** One emoji in flight across the screen. `left` is a percentage. */
export type EmojiThrow = {
	id: number;
	emoji: string;
	from: string;
	target?: string | null;
	left: number;
};

/**
 * Must match `EMOJI_PALETTE` in `crates/server/src/domain/chat.rs`: the server
 * rejects anything else, so a drifting list would silently stop working.
 */
export const EMOJI_PALETTE = ['😂', '🔥', '😱', '👏', '💀', '🤡', '❤️', '🎯'];

export const MAX_CHAT_CHARS = 200;

export type CheatPowerKind =
	| 'peek'
	| 'freeze'
	| 'steal'
	| 'double'
	| 'hijack'
	| 'rewrite'
	| 'mute'
	| 'jinx'
	| 'leech'
	| 'blind'
	| 'swap'
	| 'hint'
	| 'chaos'
	| 'shield'
	| 'rewind'
	| 'magnet'
	| 'portal'
	| 'overclock'
	| 'phantom'
	| 'curse'
	| 'crown'
	| 'reroll'
	| 'decoy'
	| 'nova';

export type CheatBudget = Record<CheatPowerKind, number>;

/** Starting budget per power: the ceiling the panel draws "2 / 3" against. */
export type CheatLimits = Record<CheatPowerKind, number>;

/** Uses left across the whole palette, for the panel header. */
export type CheatTotals = { remaining: number; limit: number };

/** Seconds left before each power is usable again (absent means ready now). */
export type CheatCooldowns = Partial<Record<CheatPowerKind, number>>;

/** Timed effects the server tracks for one player. */
export type EffectKind = 'shield' | 'chaos' | 'overclock' | 'phantom' | 'curse' | 'magnet';

export type ActiveEffect = { kind: EffectKind; seconds: number };

export type PlayerEffects = { active: ActiveEffect[]; crown_armed: boolean };

/** Powers that need a victim picked from the player list. */
export const TARGET_POWERS: CheatPowerKind[] = ['hijack', 'mute', 'jinx', 'blind', 'curse'];

export type CheatTarget = { id: string; name: string };
