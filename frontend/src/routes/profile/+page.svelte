<script lang="ts">
	import { onMount } from 'svelte';
	import { api } from '$lib/api';
	import { goto } from '$app/navigation';
	import { themeStore, themes, type Theme } from '$lib/stores/theme';
	import { avatarPresets, avatarSrc } from '$lib/avatars';

	let profile = $state<any>(null);
	let loading = $state(true);
	let saving = $state(false);
	let message = $state('');
	let messageType = $state<'success' | 'error'>('success');

	// Editable fields
	let bio = $state('');
	let country = $state('');
	let selectedTheme = $state<Theme>('dark');
	let avatarUrl = $state('');
	let avatarBroken = $state(false);

	const countries = [
		{ code: 'RU', name: 'Россия' },
		{ code: 'US', name: 'США' },
		{ code: 'GB', name: 'Великобритания' },
		{ code: 'DE', name: 'Германия' },
		{ code: 'FR', name: 'Франция' },
		{ code: 'JP', name: 'Япония' },
		{ code: 'CN', name: 'Китай' },
		{ code: 'KR', name: 'Южная Корея' },
		{ code: 'BR', name: 'Бразилия' },
		{ code: 'IN', name: 'Индия' },
	];

	onMount(async () => {
		try {
			const response = await api.profile();
			if (response.ok && response.profile) {
				profile = response.profile;
				bio = response.profile.bio || '';
				country = response.profile.country || '';
				selectedTheme = (response.profile.theme as Theme) || 'dark';
				avatarUrl = response.profile.avatar || avatarPresets[0];
				themeStore.setTheme(selectedTheme);
			} else {
				goto('/auth/login');
			}
		} catch (e) {
			goto('/auth/login');
		} finally {
			loading = false;
		}
	});

	async function saveProfile() {
		saving = true;
		message = '';
		try {
			const response = await api.updateProfile({
				bio,
				country,
				theme: selectedTheme,
				avatar: avatarUrl,
			});
			if (response.ok) {
				message = 'Профиль успешно обновлён!';
				messageType = 'success';
				themeStore.setTheme(selectedTheme);
			} else {
				message = 'Ошибка при сохранении';
				messageType = 'error';
			}
		} catch (e) {
			message = 'Ошибка соединения';
			messageType = 'error';
		} finally {
			saving = false;
			setTimeout(() => (message = ''), 3000);
		}
	}

	function selectAvatar(url: string) {
		avatarBroken = false;
		avatarUrl = url;
	}

	function selectTheme(theme: Theme) {
		selectedTheme = theme;
	}
</script>

<div class="min-h-screen bg-gradient-to-br from-slate-900 via-slate-800 to-slate-900 px-4 py-8">
	<div class="mx-auto max-w-4xl">
		<!-- Header -->
		<div class="mb-8 flex items-center justify-between">
			<h1 class="text-3xl font-bold text-white">Мой профиль</h1>
			<a
				href="/lobby"
				class="rounded-xl border border-white/10 bg-white/5 px-4 py-2 text-sm font-medium text-white transition hover:bg-white/10"
			>
				← Назад в лобби
			</a>
		</div>

		{#if loading}
			<div class="flex items-center justify-center py-20">
				<div class="h-12 w-12 animate-spin rounded-full border-4 border-white/10 border-t-blue-500"></div>
			</div>
		{:else if profile}
			<div class="space-y-6">
				<!-- Stats Card -->
				<div class="rounded-2xl border border-white/10 bg-white/5 p-6 backdrop-blur-sm">
					<div class="flex items-start gap-6">
						<!-- Avatar -->
						<div class="flex-shrink-0">
							<div class="relative">
								<div class="absolute -inset-1 rounded-full bg-gradient-to-r from-blue-500 to-purple-600 opacity-75 blur"></div>
								<div class="relative flex h-24 w-24 items-center justify-center overflow-hidden rounded-full border-4 border-white/20 bg-slate-800">
									<span class="text-3xl font-bold text-white/70">{profile.username.slice(0, 1).toUpperCase()}</span>
									{#if avatarUrl && !avatarBroken}
										<img
											src={avatarSrc(avatarUrl)}
											alt=""
											class="absolute inset-0 h-full w-full object-cover"
											onerror={() => (avatarBroken = true)}
										/>
									{/if}
								</div>
							</div>
						</div>

						<!-- User Info -->
						<div class="flex-1">
							<h2 class="text-2xl font-bold text-white">{profile.username}</h2>
							<div class="mt-2 flex flex-wrap gap-4 text-sm">
								<div class="flex items-center gap-2 text-slate-400">
									<svg class="h-4 w-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
										<path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M13 10V3L4 14h7v7l9-11h-7z" />
									</svg>
									<span>Уровень {profile.level}</span>
								</div>
								<div class="flex items-center gap-2 text-slate-400">
									<svg class="h-4 w-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
										<path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M12 8c-1.657 0-3 .895-3 2s1.343 2 3 2 3 .895 3 2-1.343 2-3 2m0-8c1.11 0 2.08.402 2.599 1M12 8V7m0 1v8m0 0v1m0-1c-1.11 0-2.08-.402-2.599-1M21 12a9 9 0 11-18 0 9 9 0 0118 0z" />
									</svg>
									<span>{profile.coins} монет</span>
								</div>
								<div class="flex items-center gap-2 text-slate-400">
									<svg class="h-4 w-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
										<path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 12l2 2 4-4m6 2a9 9 0 11-18 0 9 9 0 0118 0z" />
									</svg>
									<span>Побед: {profile.wins}/{profile.games_played}</span>
								</div>
							</div>

							<!-- XP Bar -->
							<div class="mt-4">
								<div class="mb-1 flex justify-between text-xs text-slate-400">
									<span>Опыт</span>
									<span>{profile.xp} XP</span>
								</div>
								<div class="h-2 overflow-hidden rounded-full bg-white/5">
									<div
										class="h-full bg-gradient-to-r from-blue-500 to-purple-600 transition-all"
										style="width: {((profile.xp % 100) / 100) * 100}%"
									></div>
								</div>
							</div>
						</div>
					</div>
				</div>

				<!-- Edit Form -->
				<div class="rounded-2xl border border-white/10 bg-white/5 p-6 backdrop-blur-sm">
					<h3 class="mb-4 text-lg font-semibold text-white">Редактировать профиль</h3>

					<div class="space-y-4">
						<!-- Bio -->
						<div>
							<label for="bio" class="mb-2 block text-sm font-medium text-slate-300">
								О себе
							</label>
							<textarea
								id="bio"
								bind:value={bio}
								rows="3"
								maxlength="200"
								placeholder="Расскажите о себе..."
								class="w-full rounded-xl border border-white/10 bg-white/5 px-4 py-3 text-white placeholder-slate-500 transition focus:border-blue-500/50 focus:bg-white/10 focus:outline-none focus:ring-2 focus:ring-blue-500/20"
							></textarea>
							<div class="mt-1 text-right text-xs text-slate-500">{bio.length}/200</div>
						</div>

						<!-- Country -->
						<div>
							<label for="country" class="mb-2 block text-sm font-medium text-slate-300">
								Страна
							</label>
							<select
								id="country"
								bind:value={country}
								class="w-full rounded-xl border border-white/10 bg-white/5 px-4 py-3 text-white transition focus:border-blue-500/50 focus:bg-white/10 focus:outline-none focus:ring-2 focus:ring-blue-500/20"
							>
								<option value="">Не указано</option>
								{#each countries as c}
									<option value={c.code}>{c.name}</option>
								{/each}
							</select>
						</div>

						<!-- Avatar Selection -->
						<div>
							<p class="mb-2 block text-sm font-medium text-slate-300">Аватар</p>
							<div class="grid grid-cols-6 gap-3" role="group" aria-label="Аватар">
								{#each avatarPresets as preset}
									<button
										onclick={() => selectAvatar(preset)}
										class="group relative aspect-square overflow-hidden rounded-xl border-2 transition {avatarUrl === preset ? 'border-blue-500 ring-2 ring-blue-500/50' : 'border-white/10 hover:border-white/30'}"
									>
										<img src={avatarSrc(preset)} alt="" class="h-full w-full object-cover" />
										{#if avatarUrl === preset}
											<div class="absolute inset-0 flex items-center justify-center bg-blue-500/20">
												<svg class="h-6 w-6 text-white" fill="none" stroke="currentColor" viewBox="0 0 24 24">
													<path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M5 13l4 4L19 7" />
												</svg>
											</div>
										{/if}
									</button>
								{/each}
							</div>
						</div>

						<!-- Theme Selection -->
						<div>
							<p class="mb-2 block text-sm font-medium text-slate-300">Тема оформления</p>
							<div class="grid grid-cols-2 gap-3 sm:grid-cols-3" role="group" aria-label="Тема оформления">
								{#each Object.entries(themes) as [key, theme]}
									<button
										onclick={() => selectTheme(key as Theme)}
										class="group rounded-xl border-2 p-4 text-left transition {selectedTheme === key ? 'border-blue-500 ring-2 ring-blue-500/50' : 'border-white/10 hover:border-white/30'}"
									>
										<div class="mb-2 flex gap-1">
											<div class="h-6 w-6 rounded {theme.preview.bg} border {theme.preview.border}"></div>
											<div class="h-6 w-6 rounded {theme.preview.accent}"></div>
											<span class="ml-auto text-lg">{theme.icon}</span>
										</div>
										<div class="text-sm font-medium text-white">{theme.label}</div>
									</button>
								{/each}
							</div>
						</div>

						<!-- Save Button -->
						<div class="flex items-center justify-between pt-4">
							{#if message}
								<div class="text-sm {messageType === 'success' ? 'text-green-400' : 'text-red-400'}">
									{message}
								</div>
							{:else}
								<div></div>
							{/if}
							<button
								onclick={saveProfile}
								disabled={saving}
								class="rounded-xl bg-gradient-to-r from-blue-500 to-purple-600 px-6 py-3 font-semibold text-white shadow-lg transition hover:shadow-blue-500/20 disabled:cursor-not-allowed disabled:opacity-50"
							>
								{#if saving}
									<span class="flex items-center gap-2">
										<svg class="h-5 w-5 animate-spin" fill="none" viewBox="0 0 24 24">
											<circle class="opacity-25" cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4"></circle>
											<path class="opacity-75" fill="currentColor" d="M4 12a8 8 0 018-8V0C5.373 0 0 5.373 0 12h4z"></path>
										</svg>
										Сохранение...
									</span>
								{:else}
									Сохранить изменения
								{/if}
							</button>
						</div>
					</div>
				</div>

				<!-- Achievements -->
				<div class="rounded-2xl border border-white/10 bg-white/5 p-6 backdrop-blur-sm">
					<h3 class="mb-4 text-lg font-semibold text-white">Достижения</h3>
					<div class="grid grid-cols-2 gap-4 sm:grid-cols-4">
						<div class="rounded-xl bg-gradient-to-br from-yellow-500/20 to-orange-500/20 p-4 text-center">
							<div class="emoji text-3xl">🏆</div>
							<div class="mt-2 text-sm font-medium text-white">Победитель</div>
							<div class="text-xs text-slate-400">{profile.wins} побед</div>
						</div>
						<div class="rounded-xl bg-gradient-to-br from-blue-500/20 to-purple-500/20 p-4 text-center">
							<div class="emoji text-3xl">🎮</div>
							<div class="mt-2 text-sm font-medium text-white">Геймер</div>
							<div class="text-xs text-slate-400">{profile.games_played} игр</div>
						</div>
						<div class="rounded-xl bg-gradient-to-br from-green-500/20 to-emerald-500/20 p-4 text-center">
							<div class="emoji text-3xl">⭐</div>
							<div class="mt-2 text-sm font-medium text-white">Опытный</div>
							<div class="text-xs text-slate-400">Уровень {profile.level}</div>
						</div>
						<div class="rounded-xl bg-gradient-to-br from-pink-500/20 to-rose-500/20 p-4 text-center">
							<div class="emoji text-3xl">💎</div>
							<div class="mt-2 text-sm font-medium text-white">Богач</div>
							<div class="text-xs text-slate-400">{profile.coins} монет</div>
						</div>
					</div>
				</div>
			</div>
		{/if}
	</div>
</div>
