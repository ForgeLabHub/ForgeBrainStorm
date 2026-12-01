<script lang="ts">
  import '../app.css';
  import { api } from '$lib/api';
  import { currentUser } from '$lib/stores/auth';
  import { themeStore } from '$lib/stores/theme';
  import Confirm from '$lib/components/Confirm.svelte';
  import { onMount } from 'svelte';
  import { afterNavigate } from '$app/navigation';

  let { children } = $props();

  let isLoggedIn = $state(false);
  let username = $state('');
  let userLevel = $state(1);
  let userXp = $state(0);
  let userCoins = $state(0);
  let userRole = $state('player');
  let mobileMenuOpen = $state(false);

  // Apply the saved theme on first render. The inline script in `app.html`
  // already set the attribute on <html>; this keeps the store in sync.
  themeStore.init();

  async function loadUser() {
    try {
      const response = await api.me();
      if (response.user) {
        isLoggedIn = true;
        username = response.user.username;
        userLevel = response.user.level || 1;
        userXp = response.user.xp || 0;
        userCoins = response.user.coins || 0;
        userRole = response.user.role || 'player';
        currentUser.set(response.user);
        // The profile page persists the user's theme choice — apply it globally.
        const profileTheme = (response.user as any).theme;
        if (profileTheme) {
          themeStore.setTheme(profileTheme);
        }
        return;
      }
    } catch {
      // Anonymous visitors are expected here; nothing to report.
    }
    isLoggedIn = false;
    userRole = 'player';
    currentUser.set(null);
  }

  async function logout() {
    mobileMenuOpen = false;
    try {
      await api.logout();
    } finally {
      isLoggedIn = false;
      username = '';
      currentUser.set(null);
      window.location.href = '/';
    }
  }

  onMount(loadUser);
  afterNavigate(loadUser);

  const closeMobileMenu = () => (mobileMenuOpen = false);
</script>

<div class="min-h-screen bg-[var(--theme-bg)] text-[var(--theme-text)]">
  <div class="pointer-events-none fixed inset-0 overflow-hidden">
    <div class="absolute -right-40 -top-40 h-96 w-96 animate-pulse rounded-full blur-3xl" style="background: var(--theme-glow-1)"></div>
    <div
      class="absolute -left-40 top-1/2 h-80 w-80 animate-pulse rounded-full blur-3xl"
      style="background: var(--theme-glow-2); animation-delay: 1s"
    ></div>
    <div
      class="absolute -bottom-20 right-1/3 h-72 w-72 animate-pulse rounded-full blur-3xl"
      style="background: var(--theme-glow-3); animation-delay: 2s"
    ></div>
  </div>

  <header class="sticky top-0 z-50 border-b backdrop-blur-xl" style="border-color: var(--theme-border-subtle); background: color-mix(in srgb, var(--theme-bg) 80%, transparent)">
    <nav class="mx-auto flex max-w-7xl items-center justify-between px-4 py-3 sm:px-6">
      <a href="/" class="group flex items-center gap-3" onclick={closeMobileMenu}>
        <div class="relative">
          <div
            class="absolute inset-0 rounded-xl bg-gradient-to-r from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] opacity-50 blur-md transition-opacity group-hover:opacity-80"
          ></div>
          <div
            class="relative flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] text-lg sm:h-10 sm:w-10 sm:text-xl"
          >
            🧠
          </div>
        </div>
        <span
          class="hidden bg-gradient-to-r from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] bg-clip-text text-xl font-bold text-transparent sm:block"
        >
          BrainStorm
        </span>
      </a>

      <div class="hidden items-center gap-2 md:flex">
        <a
          href="/lobby"
          class="rounded-xl px-4 py-2 text-sm font-medium text-[var(--theme-text-secondary)] transition-all hover:bg-[var(--theme-bg-elevated)] hover:text-[var(--theme-text)]"
        >
          Комнаты
        </a>
        <a
          href="/leaderboard"
          class="rounded-xl px-4 py-2 text-sm font-medium text-[var(--theme-text-secondary)] transition-all hover:bg-[var(--theme-bg-elevated)] hover:text-[var(--theme-text)]"
        >
          Рейтинг
        </a>
        <a
          href="/room/create"
          class="rounded-xl px-4 py-2 text-sm font-medium text-[var(--theme-text-secondary)] transition-all hover:bg-[var(--theme-bg-elevated)] hover:text-[var(--theme-text)]"
        >
          Создать
        </a>
        {#if userRole === 'admin' || userRole === 'owner'}
          <a
            href="/admin"
            class="rounded-xl border border-amber/40 bg-amber/10 px-4 py-2 text-sm font-medium text-amber transition-all hover:bg-amber/20"
          >
            Админка
          </a>
        {/if}
        {#if isLoggedIn}
          <a
            href="/profile"
            class="group flex items-center gap-3 rounded-xl px-3 py-2 transition-all"
            style="border: 1px solid var(--theme-border); background: var(--theme-bg-elevated)"
          >
            <div
              class="flex h-8 w-8 items-center justify-center rounded-lg bg-gradient-to-br from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] text-sm font-bold text-white"
            >
              {username.charAt(0).toUpperCase()}
            </div>
            <div class="flex flex-col">
              <span class="text-sm font-medium leading-tight text-[var(--theme-text)]">
                {username}
              </span>
              <span class="text-xs leading-tight text-[var(--theme-text-muted)]">Ур. {userLevel} · {userCoins} монет</span>
            </div>
          </a>
        {:else}
          <a href="/auth/login" class="group relative">
            <div
              class="absolute inset-0 rounded-xl bg-gradient-to-r from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] opacity-50 blur-md transition-opacity group-hover:opacity-80"
            ></div>
            <div
              class="relative rounded-xl bg-gradient-to-r from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] px-5 py-2 text-sm font-semibold text-white shadow-lg"
            >
              Войти
            </div>
          </a>
        {/if}
      </div>

      <div class="flex items-center gap-3 md:hidden">
        {#if isLoggedIn}
          <a
            href="/profile"
            class="flex h-9 w-9 items-center justify-center rounded-lg bg-gradient-to-br from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] text-sm font-bold text-white"
          >
            {username.charAt(0).toUpperCase()}
          </a>
        {:else}
          <a
            href="/auth/login"
            class="rounded-xl bg-gradient-to-r from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] px-4 py-2 text-sm font-semibold text-white"
          >
            Войти
          </a>
        {/if}

        <button
          onclick={() => (mobileMenuOpen = !mobileMenuOpen)}
          aria-label="Меню"
          aria-expanded={mobileMenuOpen}
          class="flex h-9 w-9 items-center justify-center rounded-xl text-[var(--theme-text)]"
          style="border: 1px solid var(--theme-border); background: var(--theme-bg-elevated)"
        >
          {#if mobileMenuOpen}
            <svg class="h-5 w-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M6 18L18 6M6 6l12 12" />
            </svg>
          {:else}
            <svg class="h-5 w-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 6h16M4 12h16M4 18h16" />
            </svg>
          {/if}
        </button>
      </div>
    </nav>

    {#if mobileMenuOpen}
      <div class="border-t backdrop-blur-xl md:hidden" style="border-color: var(--theme-border-subtle); background: color-mix(in srgb, var(--theme-bg) 95%, transparent)">
        <div class="mx-auto max-w-7xl space-y-1 px-4 py-4">
          <a
            href="/lobby"
            onclick={closeMobileMenu}
            class="block rounded-xl px-4 py-3 text-[var(--theme-text-secondary)] transition-all hover:bg-[var(--theme-bg-elevated)]"
          >
            Комнаты
          </a>
          <a
            href="/leaderboard"
            onclick={closeMobileMenu}
            class="block rounded-xl px-4 py-3 text-[var(--theme-text-secondary)] transition-all hover:bg-[var(--theme-bg-elevated)]"
          >
            Рейтинг
          </a>
          <a
            href="/room/create"
            onclick={closeMobileMenu}
            class="block rounded-xl px-4 py-3 text-[var(--theme-text-secondary)] transition-all hover:bg-[var(--theme-bg-elevated)]"
          >
            Создать комнату
          </a>
          {#if userRole === 'admin' || userRole === 'owner'}
            <a
              href="/admin"
              onclick={closeMobileMenu}
              class="block rounded-xl border border-amber/40 bg-amber/10 px-4 py-3 text-amber transition-all hover:bg-amber/20"
            >
              Админка
            </a>
          {/if}
          {#if isLoggedIn}
            <div class="mt-2 border-t pt-3" style="border-color: var(--theme-border-subtle)">
              <div class="flex items-center gap-3 px-2 py-2">
                <div
                  class="flex h-9 w-9 items-center justify-center rounded-lg bg-gradient-to-br from-[var(--theme-gradient-from)] to-[var(--theme-gradient-to)] text-sm font-bold text-white"
                >
                  {username.charAt(0).toUpperCase()}
                </div>
                <div>
                  <div class="text-sm font-medium text-[var(--theme-text)]">{username}</div>
                  <div class="text-xs text-[var(--theme-text-muted)]">Ур. {userLevel} · {userCoins} монет · {userXp} XP</div>
                </div>
              </div>
              <a
                href="/profile"
                onclick={closeMobileMenu}
                class="block rounded-xl px-4 py-3 text-[var(--theme-text-secondary)] transition-all hover:bg-[var(--theme-bg-elevated)]"
              >
                Профиль
              </a>
              <button
                onclick={logout}
                class="mt-1 block w-full rounded-xl px-4 py-3 text-left text-rose-300 transition-all hover:bg-rose-500/10"
              >
                Выйти
              </button>
            </div>
          {/if}
        </div>
      </div>
    {/if}
  </header>

  <main class="relative z-10 mx-auto max-w-7xl px-4 py-6 sm:px-6 sm:py-8">
    {@render children()}
  </main>

  <Confirm />

  <footer class="relative z-10 border-t px-4 py-6 backdrop-blur-xl sm:px-6" style="border-color: var(--theme-border-subtle); background: color-mix(in srgb, var(--theme-bg) 80%, transparent)">
    <div class="mx-auto flex max-w-7xl flex-col items-center justify-between gap-2 sm:flex-row">
      <p class="text-sm text-[var(--theme-text-muted)]">BrainStorm — викторина для компании</p>
      <p class="text-sm text-[var(--theme-text-muted)]">Играйте с друзьями по коду комнаты</p>
    </div>
  </footer>
</div>
