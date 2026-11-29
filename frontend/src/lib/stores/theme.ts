import { writable } from 'svelte/store';
import { browser } from '$app/environment';

export type Theme = 'dark' | 'light' | 'midnight' | 'sunset' | 'forest' | 'ocean';

export interface ThemeColors {
    name: Theme;
    label: string;
    bg: string;
    bgSecondary: string;
    bgTertiary: string;
    text: string;
    textSecondary: string;
    accent: string;
    accentHover: string;
    border: string;
    success: string;
    warning: string;
    error: string;
}

export const themes: Record<Theme, ThemeColors> = {
    dark: {
        name: 'dark',
        label: 'Тёмная',
        bg: 'bg-slate-900',
        bgSecondary: 'bg-slate-800',
        bgTertiary: 'bg-slate-700',
        text: 'text-white',
        textSecondary: 'text-slate-400',
        accent: 'bg-blue-600',
        accentHover: 'hover:bg-blue-500',
        border: 'border-slate-700',
        success: 'text-green-400',
        warning: 'text-yellow-400',
        error: 'text-red-400',
    },
    light: {
        name: 'light',
        label: 'Светлая',
        bg: 'bg-white',
        bgSecondary: 'bg-gray-100',
        bgTertiary: 'bg-gray-200',
        text: 'text-gray-900',
        textSecondary: 'text-gray-600',
        accent: 'bg-blue-600',
        accentHover: 'hover:bg-blue-500',
        border: 'border-gray-300',
        success: 'text-green-600',
        warning: 'text-yellow-600',
        error: 'text-red-600',
    },
    midnight: {
        name: 'midnight',
        label: 'Полночь',
        bg: 'bg-gray-900',
        bgSecondary: 'bg-gray-800',
        bgTertiary: 'bg-gray-700',
        text: 'text-gray-100',
        textSecondary: 'text-gray-400',
        accent: 'bg-purple-600',
        accentHover: 'hover:bg-purple-500',
        border: 'border-gray-700',
        success: 'text-green-400',
        warning: 'text-yellow-400',
        error: 'text-red-400',
    },
    sunset: {
        name: 'sunset',
        label: 'Закат',
        bg: 'bg-gradient-to-br from-orange-900 to-red-900',
        bgSecondary: 'bg-orange-800',
        bgTertiary: 'bg-orange-700',
        text: 'text-orange-50',
        textSecondary: 'text-orange-200',
        accent: 'bg-yellow-500',
        accentHover: 'hover:bg-yellow-400',
        border: 'border-orange-700',
        success: 'text-green-300',
        warning: 'text-yellow-300',
        error: 'text-red-300',
    },
    forest: {
        name: 'forest',
        label: 'Лес',
        bg: 'bg-gradient-to-br from-green-900 to-emerald-900',
        bgSecondary: 'bg-green-800',
        bgTertiary: 'bg-green-700',
        text: 'text-green-50',
        textSecondary: 'text-green-200',
        accent: 'bg-emerald-500',
        accentHover: 'hover:bg-emerald-400',
        border: 'border-green-700',
        success: 'text-green-300',
        warning: 'text-yellow-300',
        error: 'text-red-300',
    },
    ocean: {
        name: 'ocean',
        label: 'Океан',
        bg: 'bg-gradient-to-br from-blue-900 to-cyan-900',
        bgSecondary: 'bg-blue-800',
        bgTertiary: 'bg-blue-700',
        text: 'text-blue-50',
        textSecondary: 'text-blue-200',
        accent: 'bg-cyan-500',
        accentHover: 'hover:bg-cyan-400',
        border: 'border-blue-700',
        success: 'text-green-300',
        warning: 'text-yellow-300',
        error: 'text-red-300',
    },
};

function createThemeStore() {
    const initialTheme: Theme = browser
        ? (localStorage.getItem('theme') as Theme) || 'dark'
        : 'dark';

    const { subscribe, set } = writable<Theme>(initialTheme);

    return {
        subscribe,
        setTheme: (theme: Theme) => {
            set(theme);
            if (browser) {
                localStorage.setItem('theme', theme);
                document.documentElement.setAttribute('data-theme', theme);
            }
        },
        loadTheme: () => {
            if (browser) {
                const saved = localStorage.getItem('theme') as Theme;
                if (saved) {
                    set(saved);
                    document.documentElement.setAttribute('data-theme', saved);
                }
            }
        },
    };
}

export const themeStore = createThemeStore();
