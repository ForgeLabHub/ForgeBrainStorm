# ForgeBrainStorm Design System

Линейный/Vercel/Stripe-inspired дизайн-система для ForgeBrainStorm.

## Принципы

- **Чистый и минималистичный** - убираем визуальный шум, фокус на контенте
- **Профессиональный** - серьёзный вид, подходящий для продуктового приложения
- **Доступный** - высокая контрастность, семантические цвета, поддержка keyboard navigation
- **Консистентный** - единый язык дизайна во всём приложении
- **Mobile-first** - адаптивный дизайн для всех размеров экранов

## Что включено

### Design Tokens (`tokens.css`)

CSS переменные для:
- **Цветовая палитра** - primary, neutral, success, warning, error
- **Семантические цвета** - bg, text, border, accent
- **Отступы** - space scale (4px base)
- **Типографика** - font sizes, weights, line heights
- **Border radius** - от sm до 2xl
- **Shadows** - от xs до xl
- **Transitions** - fast, normal, slow
- **Z-index** - semantic layers
- **Dark mode** - автоматическая и ручная поддержка

### Компоненты

#### Button

```svelte
<script>
  import { Button } from '$lib/design-system';
</script>

<Button variant="primary" size="md">Click me</Button>
<Button variant="secondary" size="lg">Secondary</Button>
<Button variant="ghost" size="sm">Ghost</Button>
<Button variant="danger">Delete</Button>
<Button loading={true}>Loading...</Button>
```

**Props:**
- `variant`: `'primary' | 'secondary' | 'ghost' | 'danger'` (default: `'primary'`)
- `size`: `'sm' | 'md' | 'lg'` (default: `'md'`)
- `disabled`: `boolean` (default: `false`)
- `loading`: `boolean` (default: `false`)

#### Card

```svelte
<script>
  import { Card } from '$lib/design-system';
</script>

<Card hoverable={true}>
  <div class="card-header">Header</div>
  <div class="card-body">Content</div>
  <div class="card-footer">Footer</div>
</Card>
```

**Props:**
- `hoverable`: `boolean` (default: `false`)
- `clickable`: `boolean` (default: `false`)

#### Badge

```svelte
<script>
  import { Badge } from '$lib/design-system';
</script>

<Badge variant="success">Active</Badge>
<Badge variant="warning">Pending</Badge>
<Badge variant="error">Error</Badge>
```

**Props:**
- `variant`: `'default' | 'primary' | 'success' | 'warning' | 'error'` (default: `'default'`)
- `size`: `'sm' | 'md'` (default: `'md'`)

### Иконки

Все эмодзи из UI chrome заменены на SVG иконки:

```svelte
<script>
  import { TargetIcon, UsersIcon, TrophyIcon, SparklesIcon, ChartIcon, SettingsIcon } from '$lib/design-system';
</script>

<TargetIcon size={24} />
<UsersIcon size={24} />
<TrophyIcon size={24} />
<SparklesIcon size={24} />
<ChartIcon size={24} />
<SettingsIcon size={24} />
```

**Общие props для всех иконок:**
- `size`: `number` (default: `24`)
- `color`: `string` (default: `'currentColor'`)
- `strokeWidth`: `number` (default: `2`)

## Использование

### 1. Импортируйте компоненты

```svelte
<script>
  import { Button, Card, Badge } from '$lib/design-system';
  import { TargetIcon } from '$lib/design-system';
</script>
```

### 2. Используйте design tokens

```svelte
<div style="background: var(--color-bg-primary); color: var(--color-text-primary);">
  <h1 style="font-size: var(--font-size-3xl); font-weight: var(--font-weight-bold);">
    Title
  </h1>
  <p style="color: var(--color-text-secondary);">
    Description
  </p>
</div>
```

### 3. Комбинируйте с Tailwind

```svelte
<Card class="max-w-md mx-auto">
  <Button class="w-full" variant="primary">
    Get Started
  </Button>
</Card>
```

## Миграция

### Замена эмодзи на иконки

**До:**
```svelte
<div class="text-2xl">🎯</div>
```

**После:**
```svelte
<script>
  import { TargetIcon } from '$lib/design-system';
</script>

<div>
  <TargetIcon size={24} />
</div>
```

### Использование design tokens

**До:**
```svelte
<div style="background: #0a0b1a; color: #f8fafc;">
  <h1 style="font-size: 2rem; font-weight: 700;">Title</h1>
</div>
```

**После:**
```svelte
<div style="background: var(--color-bg-primary); color: var(--color-text-primary);">
  <h1 style="font-size: var(--font-size-3xl); font-weight: var(--font-weight-bold);">Title</h1>
</div>
```

## Доступность

- Все интерактивные элементы имеют focus states
- Semantic HTML для screen readers
- ARIA attributes где необходимо
- Keyboard navigation поддержка
- Высокая контрастность (WCAG AA)
- Поддержка `prefers-reduced-motion`

## Dark Mode

Дизайн-система автоматически поддерживает dark mode:

```css
/* Автоматически на основе системных настроек */
@media (prefers-color-scheme: dark) {
  :root {
    --color-bg-primary: var(--color-neutral-950);
    /* ... */
  }
}

/* Или вручную через класс */
:root.dark {
  --color-bg-primary: var(--color-neutral-950);
  /* ... */
}
```

## Best Practices

1. **Используйте design tokens** вместо хардкод значений
2. **Комбинируйте компоненты** для создания сложных UI
3. **Следуйте принципам** дизайн-системы
4. **Тестируйте на разных размерах экрана** (mobile-first)
5. **Проверяйте доступность** (keyboard navigation, screen readers)
6. **Документируйте новые компоненты** с примерами использования

## Roadmap

- [ ] Input компонент
- [ ] Modal компонент
- [ ] Tooltip компонент
- [ ] Tabs компонент
- [ ] Avatar компонент
- [ ] Alert компонент
- [ ] Progress компонент
- [ ] Skeleton компонент

## Ссылки

- [Architecture Decision Record](../../../docs/adr/0004-design-system.md)
- [Design Tokens](./tokens.css)
- [Components](./)
- [Icons](./icons/)
