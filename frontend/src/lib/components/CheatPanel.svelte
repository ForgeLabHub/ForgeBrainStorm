<script lang="ts">
	import { onMount } from 'svelte';
	import Icon, { type IconName } from '$lib/Icon.svelte';
	import {
		TARGET_POWERS,
		type CheatBudget,
		type CheatCooldowns,
		type CheatLimits,
		type CheatPowerKind,
		type CheatTarget,
		type CheatTotals
	} from '$lib/chat';

	let {
		budget,
		limits = {} as CheatLimits,
		totals = null,
		cooldowns = {},
		targets = [],
		notice = '',
		noticeTone = 'info',
		pending = [],
		canUse = false,
		onUse
	}: {
		budget: CheatBudget;
		limits?: CheatLimits;
		totals?: CheatTotals | null;
		cooldowns?: CheatCooldowns;
		targets?: CheatTarget[];
		notice?: string;
		noticeTone?: 'info' | 'success' | 'warn' | 'error';
		pending?: CheatPowerKind[];
		canUse?: boolean;
		onUse?: (power: CheatPowerKind, target: string | null, payload?: unknown) => void;
	} = $props();

	type PowerMeta = { icon: IconName; label: string; hint: string; group: string };

	/**
	 * Every power the server knows. The whole palette is rendered so a cheater
	 * sees what exists; a power with no budget left or on cooldown is disabled,
	 * not hidden — hiding it makes the panel look broken.
	 */
	const META: Record<CheatPowerKind, PowerMeta> = {
		peek: { icon: 'eye', label: 'Подсмотреть', hint: 'Верный ответ видите только вы', group: 'Информация' },
		hint: { icon: 'bulb', label: 'Подсказка', hint: 'Убрать два неверных варианта', group: 'Информация' },
		rewind: { icon: 'rewind', label: 'Откат', hint: 'Отменить свой ответ и ответить снова', group: 'Информация' },
		crown: { icon: 'crown', label: 'Корона', hint: 'Бонус, если отстаёте и ответите не позже лидера', group: 'Информация' },
		freeze: { icon: 'hourglass', label: 'Заморозка', hint: '+10 секунд всем', group: 'Время и форма' },
		reroll: { icon: 'dice', label: 'Перемешать', hint: 'Перетасовать варианты для всех', group: 'Время и форма' },
		rewrite: { icon: 'pencil', label: 'Подмена', hint: 'Заменить вопрос на свой', group: 'Время и форма' },
		chaos: { icon: 'shuffle', label: 'Хаос', hint: 'Перемешать варианты соперникам', group: 'Время и форма' },
		double: { icon: 'spark', label: '×2', hint: 'Двойные очки за ответ', group: 'Очки' },
		overclock: { icon: 'gauge', label: 'Разгон', hint: 'Ответы считаются быстрее', group: 'Очки' },
		steal: { icon: 'bolt', label: 'Кража', hint: '50 очков у лидера', group: 'Очки' },
		hijack: { icon: 'mask', label: 'Угон', hint: 'Забрать очки игрока и выбить его', group: 'Очки' },
		leech: { icon: 'drain', label: 'Вампиризм', hint: '25 очков с каждого игрока', group: 'Очки' },
		swap: { icon: 'swap', label: 'Обмен', hint: 'Поменяться очками с лидером', group: 'Очки' },
		magnet: { icon: 'magnet', label: 'Магнит', hint: 'Верные ответы соперников приносят вам очки', group: 'Очки' },
		nova: { icon: 'nova', label: 'Нова', hint: 'Бонус вам, ослепление остальным', group: 'Очки' },
		portal: { icon: 'portal', label: 'Портал', hint: 'Перейти в другую команду', group: 'Позиция' },
		shield: { icon: 'shield', label: 'Щит', hint: 'Поглотить следующую способность соперника', group: 'Защита' },
		phantom: { icon: 'ghost', label: 'Скрытность', hint: 'Ваши действия не объявляют', group: 'Защита' },
		blind: { icon: 'blind', label: 'Ослепление', hint: 'Жертва не отвечает 10 секунд', group: 'Атака' },
		mute: { icon: 'mute', label: 'Мут', hint: 'Заглушить чат игрока', group: 'Атака' },
		jinx: { icon: 'skull', label: 'Проклятие', hint: 'Следующий ответ жертвы — 0 очков', group: 'Атака' },
		curse: { icon: 'hex', label: 'Сглаз', hint: 'Уменьшить бонус за серию у игрока', group: 'Атака' },
		decoy: { icon: 'mirror', label: 'Ложная цель', hint: 'Комната увидит способность от другого', group: 'Атака' }
	};

	const GROUPS = ['Информация', 'Время и форма', 'Очки', 'Позиция', 'Защита', 'Атака'];

	// Cooldowns arrive as "seconds left when the event was sent". Keeping the
	// receipt time and ticking locally is the only way a badge reaches zero on its
	// own: the server speaks again only when something happens.
	let clock = $state(Date.now());
	let receivedAt = $state(Date.now());
	let baseCooldowns = $state<CheatCooldowns>({});

	$effect(() => {
		baseCooldowns = { ...cooldowns };
		receivedAt = Date.now();
		clock = receivedAt;
	});

	onMount(() => {
		const tick = setInterval(() => (clock = Date.now()), 500);
		return () => clearInterval(tick);
	});

	function secondsLeft(power: CheatPowerKind): number {
		const base = baseCooldowns[power] ?? 0;
		if (base <= 0) return 0;
		return Math.max(0, base - Math.floor((clock - receivedAt) / 1000));
	}

	// The palette is 24 tiles tall; open it on demand so it never pushes the
	// question off the screen. A refusal reopens it, because the reason is in here.
	let open = $state(false);
	let lastNotice = $state('');

	$effect(() => {
		if (notice && notice !== lastNotice) {
			lastNotice = notice;
			if (noticeTone === 'warn' || noticeTone === 'error') open = true;
		}
	});

	let victim = $state('');
	let victimHint = $state('');
	let rewriting = $state(false);
	let question = $state('');
	let options = $state(['', '', '', '']);
	let correct = $state(0);

	// A target who left the room must not stay selected: the server would refuse
	// the use and the button would look broken.
	$effect(() => {
		if (victim && !targets.some((player) => player.id === victim)) {
			victim = '';
		}
	});

	// With a single opponent there is nothing to choose — preselect it, otherwise
	// every targeted power would sit disabled for no visible reason.
	$effect(() => {
		if (!victim && targets.length === 1) victim = targets[0].id;
	});

	let grouped = $derived(
		GROUPS.map((group) => ({
			group,
			powers: (Object.entries(META) as [CheatPowerKind, PowerMeta][]).filter(
				([, meta]) => meta.group === group
			)
		})).filter((entry) => entry.powers.length > 0)
	);

	let left = $derived<CheatTotals>(
		totals ?? {
			remaining: (Object.keys(META) as CheatPowerKind[]).reduce(
				(sum, power) => sum + (budget[power] ?? 0),
				0
			),
			limit: (Object.keys(META) as CheatPowerKind[]).reduce(
				(sum, power) => sum + (limits[power] ?? 0),
				0
			)
		}
	);

	function isPending(power: CheatPowerKind): boolean {
		return pending.includes(power);
	}

	/** Why a power cannot be pressed right now; doubles as the button's title. */
	function blockedBy(power: CheatPowerKind): string {
		if (!canUse) return 'Доступно только во время вопроса';
		if ((budget[power] ?? 0) <= 0) return 'Заряды закончились';
		if (isPending(power)) return 'Отправляем…';
		const cooling = secondsLeft(power);
		if (cooling > 0) return `Перезарядка: ${cooling} с`;
		if (TARGET_POWERS.includes(power) && !victim) return 'Сначала выберите жертву';
		return '';
	}

	function use(power: CheatPowerKind) {
		if (blockedBy(power) !== '') return;
		if (TARGET_POWERS.includes(power)) {
			victimHint = '';
			onUse?.(power, victim);
			return;
		}
		if (power === 'rewrite') {
			rewriting = !rewriting;
			return;
		}
		onUse?.(power, null);
	}

	function submitRewrite() {
		const filled = options.map((option) => option.trim()).filter((option) => option.length > 0);
		if (question.trim().length < 3 || filled.length < 2) return;
		const index = Math.min(correct, filled.length - 1);
		onUse?.('rewrite', null, {
			question: question.trim(),
			options: filled,
			correct_index: index
		});
		rewriting = false;
		question = '';
		options = ['', '', '', ''];
		correct = 0;
	}

	const TONES: Record<string, string> = {
		info: 'cheat-notice--info',
		success: 'cheat-notice--success',
		warn: 'cheat-notice--warn',
		error: 'cheat-notice--error'
	};
</script>

<section class="cheat-panel" aria-label="Особые способности">
	<button
		type="button"
		class="cheat-head"
		aria-expanded={open}
		aria-controls="cheat-body"
		onclick={() => (open = !open)}
	>
		<span class="cheat-title">
			<Icon name="spark" class="h-4 w-4" />
			<span>Способности</span>
		</span>
		<span class="cheat-head-right">
			<span class="cheat-budget" title="Осталось зарядов из выданных на игру">
				<span class="cheat-budget-value">{left.remaining}</span>
				<span class="cheat-budget-limit">/ {left.limit}</span>
			</span>
			<span class="cheat-budget-track" aria-hidden="true">
				<span
					class="cheat-budget-fill"
					style={`width: ${left.limit > 0 ? Math.round((left.remaining / left.limit) * 100) : 0}%`}
				></span>
			</span>
			<span class="cheat-caret" class:cheat-caret--open={open} aria-hidden="true"></span>
		</span>
	</button>

	{#if open || notice || victimHint}
		<div class="cheat-notice {TONES[noticeTone] ?? TONES.info}" role="status" aria-live="polite">
			{#if victimHint}
				<span>{victimHint}</span>
			{:else if notice}
				<span title={notice}>{notice}</span>
			{:else}
				<span class="cheat-notice-idle">
					Выберите способность — комната узнает о ней, если она не скрыта
				</span>
			{/if}
		</div>
	{/if}

	<div id="cheat-body" class="cheat-body" hidden={!open}>
		{#if targets.length > 1}
			<label class="cheat-target">
				<span class="cheat-target-label">Жертва</span>
				<select bind:value={victim} class="cheat-target-select" onchange={() => (victimHint = '')}>
					<option value="">— выберите игрока —</option>
					{#each targets as player (player.id)}
						<option value={player.id}>{player.name}</option>
					{/each}
				</select>
			</label>
		{/if}

		{#each grouped as section (section.group)}
			<div class="cheat-group">
				<p class="cheat-group-title">{section.group}</p>
				<div class="cheat-grid">
					{#each section.powers as [power, meta] (power)}
						{@const charges = budget[power] ?? 0}
						{@const cap = limits[power] ?? 0}
						{@const cooling = secondsLeft(power)}
						{@const busy = isPending(power)}
						{@const blocked = blockedBy(power)}
						<button
							type="button"
							class="cheat-power"
							class:cheat-power--empty={charges <= 0}
							class:cheat-power--cooling={cooling > 0 && charges > 0}
							class:cheat-power--busy={busy}
							class:cheat-power--needs-target={TARGET_POWERS.includes(power) &&
								!victim &&
								charges > 0 &&
								cooling === 0}
							disabled={blocked !== ''}
							aria-busy={busy}
							title={`${meta.label} — ${meta.hint}${blocked ? ` (${blocked})` : ''}`}
							onclick={() => use(power)}
						>
							<span class="cheat-power-name">
								<Icon name={meta.icon} class="h-4 w-4 shrink-0" />
								{meta.label}
							</span>
							{#if busy}
								<span class="cheat-power-badge cheat-power-badge--busy">…</span>
							{:else if cooling > 0}
								<span class="cheat-power-badge cheat-power-badge--cooling">{cooling}с</span>
							{:else if cap > 0}
								<span class="cheat-power-badge" class:cheat-power-badge--empty={charges <= 0}>
									{charges}<span class="cheat-power-badge-cap">/{cap}</span>
								</span>
							{/if}
						</button>
					{/each}
				</div>
			</div>
		{/each}

		{#if rewriting}
			<form
				class="cheat-rewrite"
				onsubmit={(event) => {
					event.preventDefault();
					submitRewrite();
				}}
			>
				<p class="cheat-rewrite-note">
					Свой вопрос для всей комнаты. Верный ответ увидите только вы — остальным придётся
					угадывать.
				</p>
				<input bind:value={question} maxlength={200} placeholder="Текст вопроса" class="cheat-input" />
				<div class="cheat-rewrite-options">
					{#each options as _, index (index)}
						<label class="cheat-rewrite-option">
							<input
								type="radio"
								name="cheat-correct-option"
								checked={correct === index}
								onchange={() => (correct = index)}
								class="cheat-radio"
								aria-label="Верный вариант {index + 1}"
							/>
							<input
								bind:value={options[index]}
								maxlength={80}
								placeholder="Вариант {String.fromCharCode(65 + index)}"
								class="cheat-input cheat-input--option"
							/>
						</label>
					{/each}
				</div>
				<div class="cheat-rewrite-actions">
					<span class="cheat-rewrite-help">2–4 непустых варианта, кружок — верный</span>
					<button type="submit" class="cheat-submit" disabled={question.trim().length < 3}>
						Подменить вопрос
					</button>
				</div>
			</form>
		{/if}
	</div>
</section>

<style>
	.cheat-panel {
		display: flex;
		flex-direction: column;
		gap: var(--space-2, 0.5rem);
		padding: var(--space-3, 0.75rem);
		border-radius: var(--radius-xl, 1rem);
		border: 1px solid var(--theme-border);
		background: var(--theme-bg-card);
		color: var(--theme-text);
	}

	.cheat-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3, 0.75rem);
		width: 100%;
		padding: 0;
		background: none;
		border: 0;
		color: inherit;
		cursor: pointer;
	}

	.cheat-title {
		display: flex;
		align-items: center;
		gap: var(--space-2, 0.5rem);
		font-size: var(--font-size-xs, 0.75rem);
		font-weight: 700;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: color-mix(in srgb, var(--theme-accent-secondary) 82%, var(--theme-text));
	}

	.cheat-title-count {
		border-radius: 999px;
		padding: 0 0.35rem;
		font-size: 0.65rem;
		letter-spacing: 0;
		background: color-mix(in srgb, var(--theme-accent-secondary) 18%, transparent);
	}

	.cheat-head-right {
		display: flex;
		align-items: center;
		gap: var(--space-2, 0.5rem);
	}

	.cheat-budget {
		display: flex;
		align-items: baseline;
		gap: 0.2rem;
		font-variant-numeric: tabular-nums;
	}

	.cheat-budget-value {
		font-size: var(--font-size-base, 1rem);
		font-weight: 700;
	}

	.cheat-budget-limit {
		font-size: var(--font-size-xs, 0.75rem);
		color: var(--theme-text-muted);
	}

	.cheat-budget-track {
		flex: 0 0 44px;
		align-self: center;
		height: 5px;
		border-radius: 999px;
		overflow: hidden;
		background: var(--theme-bg-hover);
	}

	.cheat-budget-fill {
		display: block;
		height: 100%;
		border-radius: inherit;
		background: linear-gradient(90deg, var(--theme-accent), var(--theme-accent-secondary));
		transition: width 220ms ease;
	}

	.cheat-caret {
		width: 0.5rem;
		height: 0.5rem;
		border-right: 2px solid var(--theme-text-muted);
		border-bottom: 2px solid var(--theme-text-muted);
		transform: translateY(-2px) rotate(45deg);
		transition: transform 160ms ease;
	}

	.cheat-caret--open {
		transform: translateY(1px) rotate(-135deg);
	}

	.cheat-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3, 0.75rem);
	}

	.cheat-body[hidden] {
		display: none;
	}

	.cheat-target {
		display: flex;
		align-items: center;
		gap: var(--space-2, 0.5rem);
		font-size: var(--font-size-sm, 0.875rem);
	}

	.cheat-target-label {
		flex-shrink: 0;
		color: var(--theme-text-secondary);
	}

	.cheat-target-select,
	.cheat-input {
		min-width: 0;
		flex: 1;
		border-radius: var(--radius-lg, 0.75rem);
		border: 1px solid var(--theme-border);
		background: var(--theme-bg-input);
		padding: 0.35rem 0.6rem;
		font-size: var(--font-size-sm, 0.875rem);
		color: var(--theme-text);
	}

	.cheat-target-select:focus-visible,
	.cheat-input:focus-visible {
		outline: 2px solid var(--theme-accent);
		outline-offset: 1px;
	}

	.cheat-notice {
		border-radius: var(--radius-lg, 0.75rem);
		padding: 0.3rem 0.6rem;
		font-size: var(--font-size-xs, 0.75rem);
		line-height: 1.35;
		border: 1px solid var(--theme-border-subtle);
		background: var(--theme-bg-elevated);
		color: var(--theme-text-secondary);
	}

	.cheat-notice > span {
		display: block;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.cheat-notice--success {
		border-color: color-mix(in srgb, var(--theme-success) 40%, transparent);
		background: color-mix(in srgb, var(--theme-success) 10%, var(--theme-bg-card));
		color: color-mix(in srgb, var(--theme-success) 88%, var(--theme-text));
	}

	.cheat-notice--warn {
		border-color: color-mix(in srgb, var(--theme-warning) 45%, transparent);
		background: color-mix(in srgb, var(--theme-warning) 12%, var(--theme-bg-card));
		color: color-mix(in srgb, var(--theme-warning) 88%, var(--theme-text));
	}

	.cheat-notice--error {
		border-color: color-mix(in srgb, var(--theme-error) 45%, transparent);
		background: color-mix(in srgb, var(--theme-error) 12%, var(--theme-bg-card));
		color: color-mix(in srgb, var(--theme-error) 88%, var(--theme-text));
	}

	.cheat-notice-idle {
		color: var(--theme-text-muted);
	}

	.cheat-group {
		display: flex;
		flex-direction: column;
		gap: 0.3rem;
	}

	.cheat-group-title {
		font-size: 0.62rem;
		font-weight: 700;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--theme-text-muted);
	}

	.cheat-grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(9.5rem, 1fr));
		gap: 0.3rem;
	}

	.cheat-power {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 0.35rem;
		padding: 0.3rem 0.5rem;
		text-align: left;
		border-radius: var(--radius-md, 0.5rem);
		border: 1px solid var(--theme-border-subtle);
		background: var(--theme-bg-elevated);
		color: var(--theme-text);
		transition:
			border-color 140ms ease,
			background 140ms ease;
	}

	.cheat-power:hover:not(:disabled) {
		border-color: color-mix(in srgb, var(--theme-accent-secondary) 60%, transparent);
		background: color-mix(in srgb, var(--theme-accent-secondary) 12%, var(--theme-bg-card));
	}

	.cheat-power:focus-visible {
		outline: 2px solid var(--theme-accent);
		outline-offset: 1px;
	}

	.cheat-power:disabled {
		cursor: not-allowed;
	}

	.cheat-power--empty,
	.cheat-power--cooling {
		opacity: 0.5;
	}

	.cheat-power--busy {
		opacity: 0.8;
		cursor: progress;
	}

	.cheat-power--needs-target {
		border-style: dashed;
		border-color: color-mix(in srgb, var(--theme-warning) 45%, transparent);
	}

	.cheat-power-name {
		display: flex;
		align-items: center;
		gap: 0.35rem;
		min-width: 0;
		font-size: 0.78rem;
		font-weight: 600;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.cheat-power-badge {
		flex-shrink: 0;
		border-radius: 999px;
		padding: 0 0.35rem;
		font-size: 0.65rem;
		font-weight: 700;
		font-variant-numeric: tabular-nums;
		border: 1px solid color-mix(in srgb, var(--theme-accent-secondary) 40%, transparent);
		background: color-mix(in srgb, var(--theme-accent-secondary) 15%, transparent);
		color: color-mix(in srgb, var(--theme-accent-secondary) 85%, var(--theme-text));
	}

	.cheat-power-badge-cap {
		opacity: 0.6;
	}

	.cheat-power-badge--empty {
		border-color: var(--theme-border-subtle);
		background: var(--theme-bg-hover);
		color: var(--theme-text-muted);
	}

	.cheat-power-badge--cooling {
		border-color: color-mix(in srgb, var(--theme-warning) 45%, transparent);
		background: color-mix(in srgb, var(--theme-warning) 15%, transparent);
		color: color-mix(in srgb, var(--theme-warning) 88%, var(--theme-text));
	}

	.cheat-power-badge--busy {
		border-color: color-mix(in srgb, var(--theme-accent) 45%, transparent);
		background: color-mix(in srgb, var(--theme-accent) 15%, transparent);
		color: color-mix(in srgb, var(--theme-accent) 88%, var(--theme-text));
	}

	.cheat-rewrite {
		display: flex;
		flex-direction: column;
		gap: var(--space-2, 0.5rem);
		padding: var(--space-3, 0.75rem);
		border-radius: var(--radius-lg, 0.75rem);
		border: 1px solid var(--theme-border);
		background: var(--theme-bg-elevated);
	}

	.cheat-rewrite-note,
	.cheat-rewrite-help {
		font-size: var(--font-size-xs, 0.75rem);
		color: var(--theme-text-secondary);
	}

	.cheat-rewrite-options {
		display: grid;
		grid-template-columns: 1fr;
		gap: var(--space-2, 0.5rem);
	}

	@media (min-width: 640px) {
		.cheat-rewrite-options {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}

	.cheat-rewrite-option {
		display: flex;
		align-items: center;
		gap: var(--space-2, 0.5rem);
	}

	.cheat-radio {
		accent-color: var(--theme-accent-secondary);
	}

	.cheat-input--option {
		flex: 1;
	}

	.cheat-rewrite-actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2, 0.5rem);
	}

	.cheat-submit {
		border-radius: var(--radius-lg, 0.75rem);
		padding: 0.4rem 0.75rem;
		font-size: var(--font-size-xs, 0.75rem);
		font-weight: 700;
		color: var(--theme-text-inverse);
		background: var(--theme-accent-secondary);
	}

	.cheat-submit:disabled {
		opacity: 0.45;
		cursor: not-allowed;
	}
</style>
