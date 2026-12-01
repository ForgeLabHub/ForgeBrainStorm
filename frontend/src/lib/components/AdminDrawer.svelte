<script lang="ts">
	import { api, type AdminAiStatus, type AdminPlayerInfo } from '$lib/api';
	import { confirmAction } from '$lib/confirm';

	type RoomPlayer = { name: string; score: number; spectator?: boolean };

	let {
		code,
		players,
		topic,
		mode,
		currentQuestion,
		onclose
	}: {
		code: string;
		players: RoomPlayer[];
		topic: string;
		mode: string;
		currentQuestion: { question: string; options: string[] } | null;
		onclose: () => void;
	} = $props();

	type Tab = 'powers' | 'players' | 'room' | 'chat';
	let tab = $state<Tab>('powers');
	let busy = $state('');
	let notice = $state('');
	let failure = $state('');

	let target = $state('');
	let peek = $state<{ question: string; options: string[]; correct_index: number } | null>(null);

	let topicDraft = $state('');
	let modeDraft = $state('');
	let difficultyDraft = $state('medium');
	let countDraft = $state(10);
	let timerDraft = $state(30);
	let providerDraft = $state('');
	let providers = $state<string[]>([]);

	let questionDraft = $state('');
	let optionDrafts = $state<string[]>(['', '', '', '']);
	let correctDraft = $state<number | null>(null);
let correctTouched = $state(false);

	let announceDraft = $state('');

	let info = $state<AdminPlayerInfo | null>(null);
	let infoName = $state('');

	const MODES = [
		{ value: 'classic', label: 'Классика' },
		{ value: 'survival', label: 'Выживание' },
		{ value: 'marathon', label: 'Марафон' },
		{ value: 'team', label: 'Команды' },
		{ value: 'sandbox', label: 'Песочница' }
	];

	// The drawer opens over a live game, so it reads the room's real settings:
	// saving must never silently rewrite the room with guessed defaults.
	$effect(() => {
		void (async () => {
			try {
				const detail = await api.adminRoomDetail(code);
				topicDraft = detail.topic;
				modeDraft = detail.mode;
				difficultyDraft = detail.difficulty;
				countDraft = detail.question_count;
				timerDraft = detail.timer_secs;
				providerDraft = detail.ai_provider ?? '';
				if (!peek && detail.correct_index !== null) {
					correctDraft = detail.correct_index;
				}
			} catch {
				topicDraft = topic;
				modeDraft = mode;
			}
		})();
	});

	$effect(() => {
		if (currentQuestion) {
			questionDraft = currentQuestion.question;
			optionDrafts = [...currentQuestion.options];
			correctDraft = peek?.correct_index ?? null;
			correctTouched = false;
		}
	});

	$effect(() => {
		void (async () => {
			try {
				const status = await api.adminAiStatus();
				providers = status.providers ?? [];
			} catch {
				providers = [];
			}
		})();
	});

	async function run<T>(label: string, action: () => Promise<T>, message: string) {
		busy = label;
		failure = '';
		notice = '';
		try {
			await action();
			notice = message;
		} catch (error) {
			failure = error instanceof Error ? error.message : 'Не получилось';
		} finally {
			busy = '';
		}
	}

	async function usePower(power: 'peek' | 'freeze' | 'steal' | 'double') {
		const needsTarget = power === 'steal' || power === 'double';
		if (needsTarget && !target) {
			failure = 'Сначала выберите игрока';
			return;
		}
		const titles: Record<string, string> = {
			peek: 'Подсмотреть ответ?',
			freeze: 'Заморозить таймер?',
			steal: `Забрать очки у ${target}?`,
			double: `Удвоить очки ${target}?`
		};
		const ok = await confirmAction({
			title: titles[power],
			body: 'Действие применится к живой комнате прямо сейчас.',
			confirmLabel: 'Применить'
		});
		if (!ok) return;
		await run(power, async () => {
			const response = await api.adminAbility(code, power, needsTarget ? target : undefined);
			if (power === 'peek') {
				const result = response.result as unknown as {
					question: string;
					options: string[];
					correct_index: number;
				};
				peek = result;
				correctDraft = result.correct_index;
			}
		}, 'Готово');
	}

	async function kick(name: string) {
		const ok = await confirmAction({
			title: `Выгнать ${name}?`,
			body: 'Игрок вылетит из комнаты и сможет вернуться только по коду.',
			confirmLabel: 'Выгнать',
			danger: true
		});
		if (!ok) return;
		await run('kick', () => api.adminKick(code, { username: name }), `${name} больше не в комнате`);
	}

	async function makeHost(name: string) {
		await run('host', () => api.adminTakeHost(code, name), `${name} теперь хост`);
	}

	async function inspect(name: string) {
		infoName = name;
		info = null;
		failure = '';
		try {
			const response = await api.adminPlayerInfo(code, { username: name });
			info = response.player;
		} catch (error) {
			failure = error instanceof Error ? error.message : 'Не получилось';
		}
	}

	async function showInfoToPlayer() {
		if (!infoName) return;
		await run(
			'info-show',
			async () => {
				const response = await api.adminPlayerInfo(code, { username: infoName }, true);
				info = response.player;
			},
			`Данные отправлены игроку ${infoName}`
		);
	}

	async function takeHost() {
		await run('host', () => api.adminTakeHost(code), 'Хост — вы');
	}

	async function applySettings(regenerate: boolean) {
		await run(
			'settings',
			() =>
				api.adminRoomSettings(code, {
					topic: topicDraft,
					mode: modeDraft,
					difficulty: difficultyDraft,
					question_count: countDraft,
					timer_secs: timerDraft,
					ai_provider: providerDraft,
					regenerate
				}),
			regenerate ? 'Вопросы пересобраны' : 'Настройки сохранены'
		);
	}

	async function saveQuestion() {
		const options = optionDrafts.map((option) => option.trim()).filter(Boolean);
		if (!questionDraft.trim() || options.length < 2) {
			failure = 'Нужен текст вопроса и хотя бы два варианта';
			return;
		}
		await run(
			'question',
			() =>
				api.adminEditQuestion(code, {
					question: questionDraft,
					options,
					correct_index: correctTouched && correctDraft !== null ? correctDraft : undefined
				}),
			'Вопрос обновлён у всех'
		);
	}

	async function nextQuestion() {
		await run('next', () => api.adminNextQuestion(code), 'Перешли к следующему вопросу');
	}

	async function announce() {
		if (!announceDraft.trim()) return;
		await run(
			'announce',
			() => api.adminRoomAnnounce(code, announceDraft.trim()),
			'Объявление отправлено'
		);
		announceDraft = '';
	}

	async function lockChat(locked: boolean) {
		await run('chat', () => api.adminChatLock(code, locked), locked ? 'Чат закрыт' : 'Чат открыт');
	}

	async function clearChat() {
		await run('chat', () => api.adminChatClear(code), 'Чат очищен');
	}
</script>

<div class="fixed inset-0 z-50 flex justify-end">
	<button
		type="button"
		aria-label="Закрыть админку"
		class="absolute inset-0 bg-slate-950/40"
		onclick={onclose}
	></button>

	<aside
		class="relative flex h-full w-full max-w-md flex-col border-l border-white/10 bg-slate-950/95 shadow-2xl"
		aria-label="Админ-панель комнаты"
	>
		<header class="flex items-start justify-between gap-3 border-b border-white/10 px-4 py-3">
			<div>
				<h2 class="text-base font-bold text-white">Админка комнаты</h2>
				<p class="text-xs text-slate-400">
					Код <span class="font-mono tracking-wider text-slate-300">{code}</span> · игра не прерывается
				</p>
			</div>
			<button
				type="button"
				onclick={onclose}
				class="rounded-lg border border-white/10 bg-white/5 px-3 py-1.5 text-sm text-slate-300 transition hover:bg-white/10"
			>
				Закрыть
			</button>
		</header>

		<nav class="flex gap-1 border-b border-white/10 px-3 py-2 text-xs font-semibold">
			{#each [['powers', 'Способности'], ['players', 'Игроки'], ['room', 'Комната'], ['chat', 'Чат']] as [value, label] (value)}
				<button
					type="button"
					onclick={() => (tab = value as Tab)}
					class="flex-1 rounded-lg px-2 py-2 transition {tab === value
						? 'bg-violet-500/20 text-violet-200'
						: 'text-slate-400 hover:bg-white/5 hover:text-slate-200'}"
				>
					{label}
				</button>
			{/each}
		</nav>

		<div class="flex-1 space-y-4 overflow-y-auto px-4 py-4 text-sm">
			{#if notice}
				<p class="rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-emerald-200">{notice}</p>
			{/if}
			{#if failure}
				<p class="rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-red-200">{failure}</p>
			{/if}

			{#if tab === 'powers'}
				<div class="space-y-3">
					<p class="text-xs text-slate-400">
						Способности применяются к комнате и её игрокам, даже если вы не участвуете в партии.
					</p>
					<label class="block text-xs font-medium text-slate-300">
						Цель (для кражи и удвоения)
						<select
							bind:value={target}
							class="mt-1 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200"
						>
							<option value="">— выберите игрока —</option>
							{#each players as player (player.name)}
								<option value={player.name}>{player.name} · {player.score}</option>
							{/each}
						</select>
					</label>
					<div class="grid grid-cols-2 gap-2">
						<button type="button" onclick={() => usePower('peek')} disabled={busy !== ''} class="rounded-xl border border-white/10 bg-white/5 px-3 py-3 text-left transition hover:bg-white/10 disabled:opacity-50">
							<span class="block text-sm font-semibold text-white">Подсмотреть</span>
							<span class="text-[11px] text-slate-400">верный ответ</span>
						</button>
						<button type="button" onclick={() => usePower('freeze')} disabled={busy !== ''} class="rounded-xl border border-white/10 bg-white/5 px-3 py-3 text-left transition hover:bg-white/10 disabled:opacity-50">
							<span class="block text-sm font-semibold text-white">Заморозить</span>
							<span class="text-[11px] text-slate-400">+15 секунд</span>
						</button>
						<button type="button" onclick={() => usePower('steal')} disabled={busy !== ''} class="rounded-xl border border-white/10 bg-white/5 px-3 py-3 text-left transition hover:bg-white/10 disabled:opacity-50">
							<span class="block text-sm font-semibold text-white">Забрать очки</span>
							<span class="text-[11px] text-slate-400">у выбранного</span>
						</button>
						<button type="button" onclick={() => usePower('double')} disabled={busy !== ''} class="rounded-xl border border-white/10 bg-white/5 px-3 py-3 text-left transition hover:bg-white/10 disabled:opacity-50">
							<span class="block text-sm font-semibold text-white">Удвоить очки</span>
							<span class="text-[11px] text-slate-400">выбранному</span>
						</button>
					</div>
					{#if peek}
						<div class="rounded-xl border border-amber-500/30 bg-amber-500/10 p-3">
							<p class="text-xs font-semibold uppercase tracking-wide text-amber-300">Ответ под вопросом</p>
							<p class="mt-1 text-sm text-white">{peek.question}</p>
							<ul class="mt-2 space-y-1 text-xs">
								{#each peek.options as option, index (index)}
									<li class={index === peek.correct_index ? 'font-semibold text-emerald-300' : 'text-slate-400'}>
										{index === peek.correct_index ? '✓' : '·'}
										{option}
									</li>
								{/each}
							</ul>
						</div>
					{/if}
				</div>
			{/if}

			{#if tab === 'players'}
				<div class="space-y-2">
					<button type="button" onclick={takeHost} disabled={busy !== ''} class="w-full rounded-xl border border-violet-500/30 bg-violet-500/10 px-3 py-2 text-sm font-semibold text-violet-200 transition hover:bg-violet-500/20 disabled:opacity-50">
						Забрать хост себе
					</button>
					{#each players as player (player.name)}
						<div class="rounded-xl border border-white/10 bg-white/[0.03] p-3">
							<div class="flex items-center justify-between gap-2">
								<div class="min-w-0">
									<p class="truncate text-sm font-semibold text-white">{player.name}</p>
									<p class="text-[11px] text-slate-400">
										{player.score} очк.{player.spectator ? ' · наблюдает' : ''}
									</p>
								</div>
								<div class="flex shrink-0 gap-1">
									<button type="button" onclick={() => inspect(player.name)} disabled={busy !== ''} class="rounded-lg border border-violet-500/30 bg-violet-500/10 px-2 py-1 text-[11px] text-violet-200 transition hover:bg-violet-500/20 disabled:opacity-50">
										Инфо
									</button>
									<button type="button" onclick={() => makeHost(player.name)} disabled={busy !== ''} class="rounded-lg border border-white/10 bg-white/5 px-2 py-1 text-[11px] text-slate-300 transition hover:bg-white/10 disabled:opacity-50">
										Хост
									</button>
									<button type="button" onclick={() => kick(player.name)} disabled={busy !== ''} class="rounded-lg border border-red-500/30 bg-red-500/10 px-2 py-1 text-[11px] text-red-300 transition hover:bg-red-500/20 disabled:opacity-50">
										Выгнать
									</button>
								</div>
							</div>
						</div>
					{:else}
						<p class="text-xs text-slate-500">В комнате пока никого нет.</p>
					{/each}
					{#if info}
						<div class="rounded-xl border border-violet-500/30 bg-violet-500/5 p-3">
							<div class="flex items-start justify-between gap-2">
								<div class="min-w-0">
									<p class="truncate text-sm font-semibold text-white">{info.display_name}</p>
									<p class="text-[11px] text-slate-400">
										{info.username || 'гость'} · {info.is_host ? 'хост' : 'игрок'}{info.is_spectator ? ' · наблюдает' : ''}{info.is_disconnected ? ' · отключён' : ''}
									</p>
								</div>
								<button type="button" onclick={() => (info = null)} class="rounded-lg border border-white/10 bg-white/5 px-2 py-1 text-[11px] text-slate-300 transition hover:bg-white/10">
									Закрыть
								</button>
							</div>
							<dl class="mt-3 space-y-1 text-[11px]">
								{#each [
									['IP', info.client.ip],
									['Страна', info.client.country],
									['Регион', info.client.region],
									['Город', info.client.city],
									['Язык', info.client.language],
									['Клиент', info.client.user_agent],
									['Подключён', info.client.connected_at],
									['В комнате', `${info.joined_secs} с`]
								] as [label, value] (label)}
									{#if value}
										<div class="flex gap-2">
											<dt class="w-20 shrink-0 text-slate-500">{label}</dt>
											<dd class="min-w-0 break-words text-slate-200">{value}</dd>
										</div>
									{/if}
								{/each}
							</dl>
							{#if !info.client.ip && !info.client.country}
								<p class="mt-2 text-[11px] text-slate-500">
									Прокси не передал ни адреса, ни страны — сервер видит только то, что прислал клиент.
								</p>
							{/if}
							<button
								type="button"
								onclick={showInfoToPlayer}
								disabled={busy !== ''}
								class="mt-3 w-full rounded-xl border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs font-semibold text-emerald-200 transition hover:bg-emerald-500/20 disabled:opacity-50"
							>
								Показать это игроку
							</button>
						</div>
					{/if}
				</div>
			{/if}

			{#if tab === 'room'}
				<div class="space-y-3">
					<label class="block text-xs font-medium text-slate-300">
						Тема
						<input bind:value={topicDraft} class="mt-1 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200" />
					</label>
					<div class="grid grid-cols-2 gap-2">
						<label class="block text-xs font-medium text-slate-300">
							Режим
							<select bind:value={modeDraft} class="mt-1 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200">
								{#each MODES as option (option.value)}
									<option value={option.value}>{option.label}</option>
								{/each}
							</select>
						</label>
						<label class="block text-xs font-medium text-slate-300">
							Сложность
							<select bind:value={difficultyDraft} class="mt-1 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200">
								<option value="easy">Легко</option>
								<option value="medium">Средне</option>
								<option value="hard">Сложно</option>
							</select>
						</label>
						<label class="block text-xs font-medium text-slate-300">
							Вопросов
							<input type="number" min="5" max="30" bind:value={countDraft} class="mt-1 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200" />
						</label>
						<label class="block text-xs font-medium text-slate-300">
							Секунд на вопрос
							<input type="number" min="10" max="120" bind:value={timerDraft} class="mt-1 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200" />
						</label>
					</div>
					<label class="block text-xs font-medium text-slate-300">
						Нейросеть для вопросов
						<select bind:value={providerDraft} class="mt-1 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200">
							<option value="">Автовыбор</option>
							{#each providers as provider (provider)}
								<option value={provider}>{provider}</option>
							{/each}
						</select>
					</label>
					<div class="grid grid-cols-2 gap-2">
						<button type="button" onclick={() => applySettings(false)} disabled={busy !== ''} class="rounded-xl border border-white/10 bg-white/5 px-3 py-2 text-sm font-semibold text-slate-200 transition hover:bg-white/10 disabled:opacity-50">
							Сохранить
						</button>
						<button type="button" onclick={() => applySettings(true)} disabled={busy !== ''} class="rounded-xl border border-violet-500/30 bg-violet-500/15 px-3 py-2 text-sm font-semibold text-violet-200 transition hover:bg-violet-500/25 disabled:opacity-50">
							Пересобрать вопросы
						</button>
					</div>
					<button type="button" onclick={nextQuestion} disabled={busy !== ''} class="w-full rounded-xl border border-white/10 bg-white/5 px-3 py-2 text-sm font-semibold text-slate-200 transition hover:bg-white/10 disabled:opacity-50">
						Следующий вопрос
					</button>

					{#if currentQuestion}
						<div class="rounded-xl border border-white/10 bg-white/[0.03] p-3">
							<p class="text-xs font-semibold uppercase tracking-wide text-slate-400">Текущий вопрос</p>
							<textarea bind:value={questionDraft} rows="2" class="mt-2 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200"></textarea>
							<div class="mt-2 space-y-1">
								{#each optionDrafts as _option, index (index)}
									<div class="flex items-center gap-2">
										<input
											type="radio"
											name="admin-correct"
											bind:group={correctDraft}
											value={index}
											onchange={() => (correctTouched = true)}
											aria-label="Верный вариант {index + 1}"
										/>
										<input
											bind:value={optionDrafts[index]}
											class="min-w-0 flex-1 rounded-lg border border-white/10 bg-slate-900 px-2 py-1.5 text-xs text-slate-200"
											placeholder="Вариант {index + 1}"
										/>
									</div>
								{/each}
							</div>
							<p class="mt-1 text-[11px] text-slate-500">Отметьте верный вариант, только если меняете его — иначе останется прежний.</p>
							<button type="button" onclick={saveQuestion} disabled={busy !== ''} class="mt-2 w-full rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs font-semibold text-emerald-200 transition hover:bg-emerald-500/20 disabled:opacity-50">
								Обновить вопрос у всех
							</button>
						</div>
					{/if}
				</div>
			{/if}

			{#if tab === 'chat'}
				<div class="space-y-3">
					<label class="block text-xs font-medium text-slate-300">
						Объявление всем
						<textarea bind:value={announceDraft} rows="2" maxlength="200" class="mt-1 w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200"></textarea>
					</label>
					<button type="button" onclick={announce} disabled={busy !== ''} class="w-full rounded-xl border border-white/10 bg-white/5 px-3 py-2 text-sm font-semibold text-slate-200 transition hover:bg-white/10 disabled:opacity-50">
						Отправить
					</button>
					<div class="grid grid-cols-2 gap-2">
						<button type="button" onclick={() => lockChat(true)} disabled={busy !== ''} class="rounded-xl border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-sm font-semibold text-amber-200 transition hover:bg-amber-500/20 disabled:opacity-50">
							Закрыть чат
						</button>
						<button type="button" onclick={() => lockChat(false)} disabled={busy !== ''} class="rounded-xl border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-sm font-semibold text-emerald-200 transition hover:bg-emerald-500/20 disabled:opacity-50">
							Открыть чат
						</button>
					</div>
					<button type="button" onclick={clearChat} disabled={busy !== ''} class="w-full rounded-xl border border-red-500/30 bg-red-500/10 px-3 py-2 text-sm font-semibold text-red-200 transition hover:bg-red-500/20 disabled:opacity-50">
						Очистить историю чата
					</button>
				</div>
			{/if}
		</div>
	</aside>
</div>
