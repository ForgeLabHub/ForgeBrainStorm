<script lang="ts">
	import { api, type OwnerBackup, type OwnerEntry } from '$lib/api';
	import { confirmAction } from '$lib/confirm';
	import type { OwnerGhost, OwnerLogEntry, OwnerToggle } from '$lib/owner';

	type Props = {
		code: string;
		open: boolean;
		toggles: OwnerToggle;
		ghosts: OwnerGhost[];
		log: OwnerLogEntry[];
		busy: boolean;
		onclose: () => void;
		onsend: (type: string, data?: Record<string, unknown>) => void;
	};

	let { code, open, toggles, ghosts, log, busy, onclose, onsend }: Props = $props();

	type Tab = 'ai' | 'powers' | 'files';
	let tab = $state<Tab>('ai');

	let prompt = $state('');
	let logBox: HTMLDivElement | null = $state(null);

	let dirPath = $state('');
	let entries = $state<OwnerEntry[]>([]);
	let filePath = $state('');
	let fileDraft = $state('');
	let fileNotice = $state('');
	let fileFailure = $state('');
	let backups = $state<OwnerBackup[]>([]);
	let saving = $state(false);
	let codeEdit = $state(true);

	// Quick actions are the same tools the AI uses, sent directly.
	let target = $state('');
	let scoreDraft = $state(0);
	let livesDraft = $state(3);
	let announceDraft = $state('');
	let actionNotice = $state('');

	const QUICK: { tool: string; label: string }[] = [
		{ tool: 'set_score', label: 'Поставить очки' },
		{ tool: 'set_lives', label: 'Поставить жизни' },
		{ tool: 'kick', label: 'Выгнать' },
		{ tool: 'next_question', label: 'Следующий вопрос' },
		{ tool: 'end_game', label: 'Завершить игру' }
	];

	$effect(() => {
		if (!open) return;
		if (logBox) logBox.scrollTop = logBox.scrollHeight;
	});

	$effect(() => {
		if (open && tab === 'files' && entries.length === 0) void loadDir('');
	});

	async function loadDir(path: string) {
		fileFailure = '';
		try {
			const listing = await api.ownerFiles(path);
			if (listing.kind === 'file') {
				await openFile(listing.path);
				return;
			}
			dirPath = listing.path ?? '';
			entries = listing.entries ?? [];
		} catch (error) {
			fileFailure = error instanceof Error ? error.message : String(error);
		}
	}

	async function openFile(path: string) {
		fileFailure = '';
		try {
			const file = await api.ownerRead(path);
			filePath = file.path;
			fileDraft = file.content;
			fileNotice = `${file.path} · ${file.size} Б`;
		} catch (error) {
			fileFailure = error instanceof Error ? error.message : String(error);
		}
	}

	async function saveFile() {
		if (!filePath) return;
		saving = true;
		fileFailure = '';
		try {
			const result = await api.ownerWrite(filePath, fileDraft);
			fileNotice = result.backup
				? `Сохранено, бэкап ${result.backup}`
				: 'Создан новый файл';
			await refreshBackups();
		} catch (error) {
			fileFailure = error instanceof Error ? error.message : String(error);
		} finally {
			saving = false;
		}
	}

	async function refreshBackups() {
		try {
			backups = (await api.ownerBackups()).backups;
		} catch {
			backups = [];
		}
	}

	async function restore(backup: string) {
		const ok = await confirmAction({
			title: 'Откатить файл?',
			body: `Будет возвращена версия из бэкапа ${backup}.`,
			confirmLabel: 'Откатить',
			danger: true
		});
		if (!ok) return;
		try {
			const result = await api.ownerRestore(backup);
			fileNotice = `Восстановлен ${result.restored}`;
			await refreshBackups();
		} catch (error) {
			fileFailure = error instanceof Error ? error.message : String(error);
		}
	}

	function sendPrompt() {
		const text = prompt.trim();
		if (!text || busy) return;
		onsend('owner_ai_prompt', { text });
		prompt = '';
	}

	function runQuick(tool: string) {
		const args: Record<string, unknown> = {};
		if (tool === 'set_score') {
			args.player = target;
			args.score = Number(scoreDraft);
		} else if (tool === 'set_lives') {
			args.player = target;
			args.lives = Number(livesDraft);
		} else if (tool === 'kick') {
			args.player = target;
		}
		onsend('owner_action', { tool, args });
		actionNotice = `Отправлено: ${tool}`;
	}

	function toggle(key: keyof OwnerToggle) {
		onsend('owner_config', { [key]: !toggles[key] });
	}

	$effect(() => {
		if (open && tab === 'files') {
			void refreshBackups();
			void (async () => {
				try {
					codeEdit = (await api.ownerStatus()).code_edit;
				} catch {
					codeEdit = false;
				}
			})();
		}
	});
</script>

{#if open}
	<div class="fixed inset-0 z-50 flex justify-end">
		<button
			type="button"
			aria-label="Закрыть консоль владельца"
			class="absolute inset-0 bg-slate-950/50"
			onclick={onclose}
		></button>

		<aside
			class="relative flex h-full w-full max-w-lg flex-col border-l border-amber-400/20 bg-slate-950/95 shadow-2xl"
			aria-label="Консоль владельца"
		>
			<header class="flex items-start justify-between gap-3 border-b border-white/10 px-4 py-3">
				<div>
					<h2 class="text-base font-bold text-amber-200">Консоль владельца</h2>
					<p class="text-xs text-slate-400">
						Комната <span class="font-mono tracking-wider text-slate-300">{code}</span> · всё под
						вашим контролем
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
				{#each [['ai', 'ИИ'], ['powers', 'Способности'], ['files', 'Файлы']] as [value, label] (value)}
					<button
						type="button"
						onclick={() => (tab = value as Tab)}
						class="flex-1 rounded-lg px-2 py-2 transition {tab === value
							? 'bg-amber-400/20 text-amber-200'
							: 'text-slate-400 hover:bg-white/5 hover:text-slate-200'}"
					>
						{label}
					</button>
				{/each}
			</nav>

			<div class="flex-1 space-y-4 overflow-y-auto px-4 py-4 text-sm">
				{#if tab === 'ai'}
					<div
						bind:this={logBox}
						class="max-h-[46vh] space-y-2 overflow-y-auto rounded-xl border border-white/10 bg-slate-900/60 p-3 text-xs"
					>
						{#if log.length === 0}
							<p class="text-slate-500">
								Напишите, что сделать: «поставь Ане 500 очков», «поменяй вопрос на …»,
								«открой frontend/src/routes/+page.svelte и поменяй заголовок».
							</p>
						{/if}
						{#each log as entry, index (index)}
							{#if entry.kind === 'prompt'}
								<p class="text-right text-amber-200">› {entry.text}</p>
							{:else if entry.kind === 'thinking'}
								<p class="text-slate-500">ИИ думает…</p>
							{:else if entry.kind === 'answer'}
								<p class="text-slate-200">{entry.text}</p>
							{:else if entry.kind === 'error'}
								<p class="text-red-300">{entry.text}</p>
							{:else if entry.kind === 'result' || entry.kind === 'action'}
								<p class={entry.ok ? 'text-emerald-300' : 'text-red-300'}>{entry.text}</p>
							{:else if entry.kind === 'plan'}
								<div class="rounded-lg border border-amber-400/30 bg-amber-400/5 p-2">
									{#if entry.plan.reply}
										<p class="mb-2 text-slate-200">{entry.plan.reply}</p>
									{/if}
									<ul class="space-y-1">
										{#each entry.plan.steps as step, stepIndex (stepIndex)}
											<li class="flex gap-2 text-slate-300">
												<span class="text-amber-300">{stepIndex + 1}.</span>
												<span>{step.summary}{step.note ? ` — ${step.note}` : ''}</span>
											</li>
										{/each}
									</ul>
									<div class="mt-2 flex gap-2">
										<button
											type="button"
											onclick={() => onsend('owner_ai_confirm', { id: entry.plan.id })}
											class="flex-1 rounded-lg border border-emerald-500/40 bg-emerald-500/15 px-3 py-1.5 font-semibold text-emerald-200 transition hover:bg-emerald-500/25"
										>
											Выполнить
										</button>
										<button
											type="button"
											onclick={() => onsend('owner_ai_cancel', {})}
											class="rounded-lg border border-white/10 bg-white/5 px-3 py-1.5 text-slate-300 transition hover:bg-white/10"
										>
											Отмена
										</button>
									</div>
								</div>
							{/if}
						{/each}
					</div>

					<div class="flex gap-2">
						<textarea
							bind:value={prompt}
							rows="2"
							placeholder="Что сделать?"
							onkeydown={(event) => {
								if (event.key === 'Enter' && !event.shiftKey) {
									event.preventDefault();
									sendPrompt();
								}
							}}
							class="min-h-11 flex-1 resize-none rounded-xl border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200"
						></textarea>
						<button
							type="button"
							onclick={sendPrompt}
							disabled={busy || prompt.trim() === ''}
							class="rounded-xl border border-amber-400/40 bg-amber-400/15 px-4 text-sm font-semibold text-amber-200 transition hover:bg-amber-400/25 disabled:opacity-40"
						>
							{busy ? '…' : 'Спросить'}
						</button>
					</div>
					<p class="text-[11px] text-slate-500">
						ИИ сначала предлагает шаги, выполняет их только после вашего подтверждения.
					</p>
				{:else if tab === 'powers'}
					<div class="space-y-3">
						<div class="rounded-xl border border-white/10 bg-slate-900/60 p-3">
							<p class="mb-2 text-xs font-semibold text-slate-300">Режимы владельца</p>
							<label class="flex items-center justify-between gap-3 py-1 text-xs text-slate-300">
								<span>Призрак — меня не видно в списке и нельзя выбрать целью</span>
								<input
									type="checkbox"
									checked={toggles.ghost}
									onchange={() => toggle('ghost')}
									class="h-4 w-4 accent-amber-400"
								/>
							</label>
							<label class="flex items-center justify-between gap-3 py-1 text-xs text-slate-300">
								<span>Безлимитные читы</span>
								<input
									type="checkbox"
									checked={toggles.infinite_cheats}
									onchange={() => toggle('infinite_cheats')}
									class="h-4 w-4 accent-amber-400"
								/>
							</label>
							<label class="flex items-center justify-between gap-3 py-1 text-xs text-slate-300">
								<span>Панель читера включена</span>
								<input
									type="checkbox"
									checked={toggles.cheat}
									onchange={() => toggle('cheat')}
									class="h-4 w-4 accent-amber-400"
								/>
							</label>
						</div>

						{#if ghosts.length > 0}
							<div class="rounded-xl border border-violet-500/30 bg-violet-500/10 p-3 text-xs">
								<p class="mb-1 font-semibold text-violet-200">Призраки в комнате</p>
								{#each ghosts as ghost (ghost.name)}
									<p class="text-slate-300">{ghost.name} · {ghost.score} очков</p>
								{/each}
							</div>
						{/if}

						<div class="space-y-2 rounded-xl border border-white/10 bg-slate-900/60 p-3">
							<p class="text-xs font-semibold text-slate-300">Быстрые действия</p>
							<input
								bind:value={target}
								placeholder="Имя игрока"
								class="w-full rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200"
							/>
							<div class="grid grid-cols-2 gap-2">
								<input
									type="number"
									bind:value={scoreDraft}
									class="rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200"
								/>
								<input
									type="number"
									min="0"
									max="9"
									bind:value={livesDraft}
									class="rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200"
								/>
							</div>
							<div class="grid grid-cols-2 gap-2">
								{#each QUICK as action (action.tool)}
									<button
										type="button"
										onclick={() => runQuick(action.tool)}
										class="rounded-lg border border-white/10 bg-white/5 px-2 py-2 text-xs font-semibold text-slate-200 transition hover:bg-white/10"
									>
										{action.label}
									</button>
								{/each}
							</div>
						</div>

						<div class="space-y-2 rounded-xl border border-white/10 bg-slate-900/60 p-3">
							<p class="text-xs font-semibold text-slate-300">Объявление</p>
							<div class="flex gap-2">
								<input
									bind:value={announceDraft}
									placeholder="Текст для всех"
									class="flex-1 rounded-lg border border-white/10 bg-slate-900 px-3 py-2 text-sm text-slate-200"
								/>
								<button
									type="button"
									onclick={() => {
										onsend('owner_action', { tool: 'announce', args: { text: announceDraft } });
										announceDraft = '';
									}}
									class="rounded-lg border border-amber-400/40 bg-amber-400/15 px-3 py-2 text-xs font-semibold text-amber-200"
								>
									Сказать
								</button>
							</div>
						</div>

						{#if actionNotice}
							<p class="text-[11px] text-slate-500">{actionNotice}</p>
						{/if}
					</div>
				{:else}
					<div class="space-y-2">
						{#if !codeEdit}
							<p class="rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-200">
								Редактирование кода выключено на сервере (OWNER_CODE_EDIT=0).
							</p>
						{/if}
						<div class="flex items-center gap-2 text-xs text-slate-400">
							<button
								type="button"
								onclick={() => loadDir('')}
								class="rounded-lg border border-white/10 bg-white/5 px-2 py-1 text-slate-300"
							>
								Корень
							</button>
							<span class="truncate font-mono">/{dirPath}</span>
						</div>

						<div class="max-h-52 overflow-y-auto rounded-xl border border-white/10 bg-slate-900/60 p-2 text-xs">
							{#each entries as entry (entry.name)}
								<button
									type="button"
									onclick={() =>
										entry.dir
											? loadDir(dirPath ? `${dirPath}/${entry.name}` : entry.name)
											: openFile(dirPath ? `${dirPath}/${entry.name}` : entry.name)}
									class="flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-left text-slate-300 hover:bg-white/5"
								>
									<span class="truncate">{entry.dir ? '📁' : '📄'} {entry.name}</span>
									{#if !entry.dir}
										<span class="shrink-0 text-slate-500">{entry.size} Б</span>
									{/if}
								</button>
							{:else}
								<p class="px-2 py-1 text-slate-500">Пусто</p>
							{/each}
						</div>

						{#if filePath}
							<p class="font-mono text-xs text-slate-400">{filePath}</p>
							<textarea
								bind:value={fileDraft}
								rows="12"
								spellcheck="false"
								class="w-full rounded-xl border border-white/10 bg-slate-900 px-3 py-2 font-mono text-xs text-slate-200"
							></textarea>
							<button
								type="button"
								onclick={saveFile}
								disabled={saving}
								class="w-full rounded-xl border border-emerald-500/40 bg-emerald-500/15 px-3 py-2 text-sm font-semibold text-emerald-200 transition hover:bg-emerald-500/25 disabled:opacity-50"
							>
								{saving ? 'Сохраняю…' : 'Сохранить (с бэкапом)'}
							</button>
						{/if}

						{#if backups.length > 0}
							<div class="space-y-1 rounded-xl border border-white/10 bg-slate-900/60 p-2 text-xs">
								<p class="font-semibold text-slate-300">Бэкапы</p>
								{#each backups.slice(0, 6) as backup (backup.id)}
									<div class="flex items-center justify-between gap-2">
										<span class="truncate text-slate-400">{backup.path} · {backup.saved_at}</span>
										<button
											type="button"
											onclick={() => restore(backup.id)}
											class="shrink-0 rounded-md border border-white/10 px-2 py-0.5 text-slate-300 hover:bg-white/10"
										>
											Откатить
										</button>
									</div>
								{/each}
							</div>
						{/if}

						{#if fileNotice}
							<p class="text-xs text-emerald-300">{fileNotice}</p>
						{/if}
						{#if fileFailure}
							<p class="text-xs text-red-300">{fileFailure}</p>
						{/if}
					</div>
				{/if}
			</div>
		</aside>
	</div>
{/if}
