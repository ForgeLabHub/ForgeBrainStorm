<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '$lib/api';
  import { currentUser } from '$lib/stores/auth';
  import Icon from '$lib/components/Icon.svelte';
  import { initial, plural } from '$lib/ui';

  type Row = {
    rank: number;
    username: string;
    total_score: number;
    games_played: number;
    wins: number;
  };

  let rows: Row[] = [];
  let loading = true;
  let error = '';

  onMount(async () => {
    try {
      const response = await api.topPlayers(50);
      rows = (response.players || []) as unknown as Row[];
    } catch {
      error = 'Не удалось загрузить рейтинг';
    } finally {
      loading = false;
    }
  });

  $: me = $currentUser?.username ?? '';
  $: podium = rows.slice(0, 3);
  $: rest = rows.slice(3);

  // Emoji medals render as tofu on machines without an emoji font, so the
  // place is drawn instead.
  const podiumTone = [
    { ring: 'border-amber/50 bg-amber/10', badge: 'bg-amber text-ink-950' },
    { ring: 'border-line bg-ink-850', badge: 'bg-ink-700 text-chalk' },
    { ring: 'border-line bg-ink-850', badge: 'bg-ink-700 text-chalk' }
  ];

  function games(n: number): string {
    return `${n} ${plural(n, 'партия', 'партии', 'партий')}`;
  }

  function wins(n: number): string {
    return `${n} ${plural(n, 'победа', 'победы', 'побед')}`;
  }

  function winRate(row: Row): number {
    return row.games_played > 0 ? Math.round((row.wins / row.games_played) * 100) : 0;
  }
</script>

<div class="mx-auto w-full max-w-3xl">
  <header class="mb-5 sm:mb-7">
    <h1 class="font-display text-[26px] leading-tight tracking-tight text-chalk sm:text-3xl">Рейтинг</h1>
    <p class="mt-1 max-w-[46ch] text-sm text-dim">
      Сумма очков за все партии. Победа — первое место в комнате; место в таблице решают очки, при
      равенстве — число побед.
    </p>
  </header>

  {#if loading}
    <div class="mb-3 grid grid-cols-3 gap-2 sm:gap-3">
      {#each [0, 1, 2] as card}
        <div class="h-28 animate-pulse rounded-xl2 border border-line/50 bg-ink-850" class:opacity-60={card !== 0}></div>
      {/each}
    </div>
    <div class="space-y-2">
      {#each [0, 1, 2, 3] as row}
        <div class="h-14 animate-pulse rounded-[14px] border border-line/50 bg-ink-850" class:opacity-50={row > 1}></div>
      {/each}
    </div>
  {:else if error}
    <p class="rounded-[14px] border border-coral/30 bg-coral/10 px-4 py-3 text-sm text-coral">{error}</p>
  {:else if rows.length === 0}
    <div class="rounded-xl2 border border-line bg-ink-850 p-6 text-center sm:p-8">
      <span class="mx-auto grid h-12 w-12 place-items-center rounded-full border border-line bg-ink-900 text-dim">
        <Icon name="trophy" size={22} />
      </span>
      <p class="mt-3 font-medium text-chalk">Рейтинг пока пуст</p>
      <p class="mx-auto mt-1 max-w-[38ch] text-sm text-dim">
        Сыграйте партию до конца — результат появится здесь автоматически.
      </p>
      <a href="/room/create" class="mt-4 inline-flex min-h-11 items-center rounded-xl bg-amber px-5 font-semibold text-ink-950">
        Создать комнату
      </a>
    </div>
  {:else}
    <!-- Top three are the only rows worth decorating -->
    <div class="mb-3 grid grid-cols-3 items-end gap-2 sm:gap-3">
      {#each podium as row, index}
        <div
          class="flex flex-col items-center rounded-xl2 border px-2 py-3 text-center sm:px-3 sm:py-4 {podiumTone[index].ring} {row.username === me ? 'ring-1 ring-amber/60' : ''}"
        >
          <span class="grid h-6 w-6 place-items-center rounded-full text-xs font-bold {podiumTone[index].badge}">
            {index + 1}
          </span>
          <span class="mt-1 grid h-9 w-9 place-items-center rounded-full bg-ink-700 text-sm font-semibold text-chalk sm:h-10 sm:w-10">
            {initial(row.username)}
          </span>
          <p class="mt-1.5 w-full truncate text-xs font-semibold text-chalk sm:text-sm" title={row.username}>
            {row.username}
          </p>
          <p class="digits text-base font-semibold text-amber sm:text-lg">{row.total_score}</p>
          <p class="text-[10px] leading-tight text-dim sm:text-xs">{wins(row.wins)}</p>
        </div>
      {/each}
    </div>

    {#if rest.length > 0}
      <ol class="space-y-1.5">
        {#each rest as row}
          <li
            class="flex items-center gap-3 rounded-[14px] border px-3 py-2.5 {row.username === me
              ? 'border-amber/60 bg-ink-800'
              : 'border-line/70 bg-ink-850'}"
          >
            <span class="digits w-7 shrink-0 text-center text-sm text-dim">{row.rank}</span>
            <span class="grid h-9 w-9 shrink-0 place-items-center rounded-full bg-ink-700 text-xs font-semibold text-chalk">
              {initial(row.username)}
            </span>
            <div class="min-w-0 flex-1">
              <p class="truncate text-sm font-medium text-chalk">
                {row.username}
                {#if row.username === me}<span class="ml-1.5 text-xs text-amber">вы</span>{/if}
              </p>
              <p class="text-xs text-dim">
                {games(row.games_played)} · {wins(row.wins)} · {winRate(row)}% побед
              </p>
            </div>
            <span class="digits shrink-0 text-base text-chalk">{row.total_score}</span>
          </li>
        {/each}
      </ol>
    {/if}

    {#if !rows.some((row) => row.username === me)}
      <p class="mt-4 text-center text-xs text-dim">
        Вас пока нет в таблице — сыграйте партию до конца, и очки попадут сюда.
      </p>
    {/if}
  {/if}
</div>
