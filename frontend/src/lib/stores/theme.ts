import { writable } from 'svelte/store';
import { browser } from '$app/environment';

export type Theme = 'dark' | 'light' | 'midnight' | 'sunset' | 'forest' | 'ocean';

/**
 * Цветовая палитра каждой темы.
 *
 * `preview` используется для миниатюры в профиле — это простые Tailwind-классы,
 * которые не зависят от CSS-переменных и работают как статичный предпросмотр.
 *
 * Реальные цвета применяются через CSS-переменные (`--theme-*`),
 * которые определены в `app.css` и переопределяются атрибутом `[data-theme]`.
 */
export interface ThemeColors {
	name: Theme;
	label: string;
	/** Иконка-эмодзи для быстрого узнавания. */
	icon: string;
	/** Миниатюра для превью в настройках (не влияет на реальные цвета). */
	preview: {
		bg: string;
		accent: string;
		border: string;
	};
}

export const themes: Record<Theme, ThemeColors> = {
	dark: {
		name: 'dark',
		label: 'Тёмная',
		icon: '🌙',
		preview: { bg: 'bg-slate-950', accent: 'bg-blue-500', border: 'border-slate-700' },
	},
	light: {
		name: 'light',
		label: 'Светлая',
		icon: '☀️',
		preview: { bg: 'bg-white', accent: 'bg-blue-500', border: 'border-gray-300' },
	},
	midnight: {
		name: 'midnight',
		label: 'Полночь',
		icon: '🌌',
		preview: { bg: 'bg-indigo-950', accent: 'bg-purple-500', border: 'border-indigo-800' },
	},
	sunset: {
		name: 'sunset',
		label: 'Закат',
		icon: '🌅',
		preview: { bg: 'bg-orange-950', accent: 'bg-amber-500', border: 'border-orange-800' },
	},
	forest: {
		name: 'forest',
		label: 'Лес',
		icon: '🌲',
		preview: { bg: 'bg-emerald-950', accent: 'bg-emerald-500', border: 'border-emerald-800' },
	},
	ocean: {
		name: 'ocean',
		label: 'Океан',
		icon: '🌊',
		preview: { bg: 'bg-cyan-950', accent: 'bg-cyan-500', border: 'border-cyan-800' },
	},
};

export const THEME_LIST = Object.keys(themes) as Theme[];

function createThemeStore() {
	const initialTheme: Theme = browser ? (localStorage.getItem('theme') as Theme) || 'dark' : 'dark';

	const { subscribe, set } = writable<Theme>(initialTheme);

	function applyTheme(theme: Theme) {
		if (!browser) return;
		const root = document.documentElement;
		root.setAttribute('data-theme', theme);
		// Для совместимости: .dark класс для компонентов, которые его ожидают.
		root.classList.toggle('dark', theme !== 'light');
		localStorage.setItem('theme', theme);
	}

	return {
		subscribe,
		setTheme: (theme: Theme) => {
			set(theme);
			applyTheme(theme);
		},
		/** Вызывать при монтировании, чтобы синхронизировать DOM с хранилищем. */
		init: () => {
			if (browser) {
				const saved = (localStorage.getItem('theme') as Theme) || 'dark';
				set(saved);
				applyTheme(saved);
			}
		},
	};
}

export const themeStore = createThemeStore();
