/**
 * Shared types for the owner console.
 *
 * The drawer renders them, the room page stores them, and the server sends them
 * over the socket — one definition keeps the three in step.
 */

export type OwnerToggle = { ghost: boolean; infinite_cheats: boolean; cheat: boolean };

export type OwnerPlanStep = {
tool: string;
args: Record<string, unknown>;
note?: string;
summary: string;
preview?: Record<string, unknown>;
};

export type OwnerPlan = { id: number; reply: string; steps: OwnerPlanStep[] };

export type OwnerGhost = { id?: string; name: string; score: number; lives?: number };

export type OwnerLogEntry =
| { kind: 'prompt'; text: string }
| { kind: 'thinking' }
| { kind: 'answer'; text: string }
| { kind: 'plan'; plan: OwnerPlan }
| { kind: 'result'; text: string; ok: boolean }
| { kind: 'error'; text: string }
| { kind: 'action'; text: string; ok: boolean };
