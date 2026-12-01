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

#### Input

```svelte
<script>
  import { Input } from '$lib/design-system';
  let value = '';
</script>

<Input 
  label="Email" 
  type="email" 
  bind:value 
  placeholder="Enter your email"
/>

<Input 
  label="Password" 
  type="password" 
  error="Password is required"
/>
```

**Props:**
- `type`: `'text' | 'email' | 'password' | 'number' | 'tel' | 'url'` (default: `'text'`)
- `value`: `string` (bindable)
- `placeholder`: `string`
- `label`: `string`
- `error`: `string` (shows red border when present)
- `disabled`: `boolean` (default: `false`)
- `size`: `'sm' | 'md' | 'lg'` (default: `'md'`)

#### Modal

```svelte
<script>
  import { Modal, Button } from '$lib/design-system';
  let open = false;
</script>

<Button on:click={() => open = true}>Open Modal</Button>

<Modal bind:open title="Confirm Action" size="md">
  <p>Are you sure you want to proceed?</p>
  
  <div slot="footer">
    <Button variant="secondary" on:click={() => open = false}>Cancel</Button>
    <Button variant="primary">Confirm</Button>
  </div>
</Modal>
```

**Props:**
- `open`: `boolean` (bindable)
- `title`: `string`
- `size`: `'sm' | 'md' | 'lg' | 'xl'` (default: `'md'`)
- `closeOnBackdrop`: `boolean` (default: `true`)
- `closeOnEscape`: `boolean` (default: `true`)

**Features:**
- Focus trap
- Keyboard navigation (Escape to close)
- Body scroll lock
- Accessible (ARIA attributes)
- Backdrop blur

#### Alert

```svelte
<script>
  import { Alert } from '$lib/design-system';
</script>

<Alert variant="success" title="Success!">
  Your changes have been saved.
</Alert>

<Alert variant="error" dismissible={true}>
  Something went wrong. Please try again.
</Alert>
```

**Props:**
- `variant`: `'info' | 'success' | 'warning' | 'error'` (default: `'info'`)
- `title`: `string`
- `dismissible`: `boolean` (default: `false`)

#### Avatar

```svelte
<script>
  import { Avatar } from '$lib/design-system';
</script>

<!-- With image -->
<Avatar src="/user.jpg" alt="John Doe" size="md" />

<!-- With initials fallback -->
<Avatar name="John Doe" size="lg" color="#3b82f6" />
```

**Props:**
- `src`: `string` (image URL, optional)
- `alt`: `string` (alt text)
- `name`: `string` (for initials fallback)
- `size`: `'sm' | 'md' | 'lg' | 'xl'` (default: `'md'`)
- `color`: `string` (background color for initials)

#### Tooltip

```svelte
<script>
  import { Tooltip, Button } from '$lib/design-system';
</script>

<Tooltip text="Save changes" position="top">
  <Button>Save</Button>
</Tooltip>
```

**Props:**
- `text`: `string` (tooltip text)
- `position`: `'top' | 'bottom' | 'left' | 'right'` (default: `'top'`)
- `disabled`: `boolean` (default: `false`)

#### Tabs

```svelte
<script>
  import { Tabs } from '$lib/design-system';
  
  const tabs = [
    { id: 'tab1', label: 'Overview' },
    { id: 'tab2', label: 'Details' },
    { id: 'tab3', label: 'Settings' }
  ];
  
  let activeTab = 'tab1';
</script>

<Tabs {tabs} bind:activeTab>
  <div slot="tab1">Overview content</div>
  <div slot="tab2">Details content</div>
  <div slot="tab3">Settings content</div>
</Tabs>
```

**Props:**
- `tabs`: `Array<{ id: string, label: string }>`
- `activeTab`: `string` (bindable)

**Features:**
- Keyboard navigation (Arrow keys, Home, End)
- Accessible (ARIA attributes)
- Animated tab switching

#### Progress

```svelte
<script>
  import { Progress } from '$lib/design-system';
</script>

<Progress value={75} label="Upload progress" showPercentage={true} />
<Progress value={50} variant="success" size="lg" />
```

**Props:**
- `value`: `number` (0-100)
- `label`: `string`
- `showPercentage`: `boolean` (default: `false`)
- `size`: `'sm' | 'md' | 'lg'` (default: `'md'`)
- `variant`: `'primary' | 'success' | 'warning' | 'error'` (default: `'primary'`)

#### Skeleton

```svelte
<script>
  import { Skeleton } from '$lib/design-system';
</script>

<!-- Text skeleton -->
<Skeleton variant="text" lines={3} />

<!-- Circular skeleton (for avatars) -->
<Skeleton variant="circular" width="40px" height="40px" />

<!-- Rectangular skeleton (for images/cards) -->
<Skeleton variant="rectangular" width="100%" height="200px" />
```

**Props:**
- `variant`: `'text' | 'circular' | 'rectangular'` (default: `'text'`)
- `width`: `string` (CSS value, default: `'100%'`)
- `height`: `string` (CSS value)
- `lines`: `number` (for text variant, default: `1`)

### Иконки

Все эмодзи из UI chrome заменены на SVG иконки:

```svelte
<script>
  import { 
    TargetIcon, 
    UsersIcon, 
    TrophyIcon, 
    SparklesIcon, 
    ChartIcon, 
    SettingsIcon 
  } from '$lib/design-system';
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
  import { Button, Card, Badge, Input, Modal } from '$lib/design-system';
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

Все компоненты следуют best practices доступности:

- ✅ **Keyboard navigation** - все интерактивные элементы доступны с клавиатуры
- ✅ **Focus indicators** - видимые focus states
- ✅ **ARIA attributes** - семантические роли и состояния
- ✅ **Screen readers** - правильные label и aria-label
- ✅ **High contrast** - соответствует WCAG AA
- ✅ **Reduced motion** - уважает `prefers-reduced-motion`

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

## Компоненты (полный список)

- ✅ Button
- ✅ Card
- ✅ Badge
- ✅ Input
- ✅ Modal
- ✅ Alert
- ✅ Avatar
- ✅ Tooltip
- ✅ Tabs
- ✅ Progress
- ✅ Skeleton
- ✅ Icons (6 SVG иконок)

## Roadmap

- [ ] Dropdown компонент
- [ ] Select компонент
- [ ] Checkbox компонент
- [ ] Radio компонент
- [ ] Toggle компонент
- [ ] Accordion компонент
- [ ] Breadcrumbs компонент
- [ ] Pagination компонент
- [ ] Table компонент
- [ ] Toast/Notification компонент

## Ссылки

- [Architecture Decision Record](../../../../docs/adr/0004-design-system.md)
- [Design Tokens](./tokens.css)
- [Components](./)
- [Icons](./icons/)
