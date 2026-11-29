/**
 * Built-in avatars, drawn as inline SVG so a profile never depends on a
 * third-party image host being reachable. Stored as `preset:<n>` in the DB;
 * anything that is not a known id is rendered as-is (old URL avatars keep
 * working) with the caller's initial as the fallback.
 */
type Preset = { id: string; from: string; to: string; art: string };

const PRESETS: Preset[] = [
	{
		id: 'preset:1',
		from: '#6366f1',
		to: '#8b5cf6',
		art: '<circle cx="48" cy="48" r="22" fill="none" stroke="#fff" stroke-width="6"/><circle cx="48" cy="26" r="6" fill="#fff"/>'
	},
	{
		id: 'preset:2',
		from: '#0ea5e9',
		to: '#22d3ee',
		art: '<path d="M48 22 74 68H22z" fill="#fff" fill-opacity=".9"/>'
	},
	{
		id: 'preset:3',
		from: '#f59e0b',
		to: '#ef4444',
		art: '<rect x="28" y="28" width="40" height="40" rx="8" transform="rotate(45 48 48)" fill="#fff" fill-opacity=".9"/>'
	},
	{
		id: 'preset:4',
		from: '#10b981',
		to: '#84cc16',
		art: '<rect x="22" y="40" width="20" height="16" rx="8" fill="#fff" fill-opacity=".85"/><rect x="54" y="40" width="20" height="16" rx="8" fill="#fff" fill-opacity=".55"/>'
	},
	{
		id: 'preset:5',
		from: '#ec4899',
		to: '#a855f7',
		art: '<path d="M54 20 30 54h16l-6 22 26-36H50z" fill="#fff" fill-opacity=".9"/>'
	},
	{
		id: 'preset:6',
		from: '#64748b',
		to: '#0f172a',
		art: '<path d="M48 20 71 34v28L48 76 25 62V34z" fill="none" stroke="#fff" stroke-width="6" stroke-linejoin="round"/>'
	}
];

function svg(preset: Preset): string {
	const body = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${preset.from}"/><stop offset="1" stop-color="${preset.to}"/></linearGradient></defs><rect width="96" height="96" fill="url(#g)"/>${preset.art}</svg>`;
	return `data:image/svg+xml,${encodeURIComponent(body)}`;
}

export const avatarPresets = PRESETS.map((preset) => preset.id);

export function avatarSrc(value: string | undefined | null): string {
	const preset = PRESETS.find((item) => item.id === value);
	if (preset) return svg(preset);
	return value ?? '';
}
