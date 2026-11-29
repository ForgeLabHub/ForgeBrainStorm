# Mobile-First Responsive Design Guide

Руководство по mobile-first responsive дизайну для ForgeBrainStorm.

## Принципы

1. **Mobile-First** - начинаем с мобильной версии, затем добавляем desktop стили
2. **Touch-Friendly** - минимальный размер touch targets: 44x44px
3. **Performance** - оптимизация для медленных мобильных соединений
4. **Accessibility** - поддержка screen readers и keyboard navigation
5. **Safe Areas** - поддержка notched devices (iPhone X+)

## Breakpoints

```css
/* Mobile (default) */
0 - 640px

/* Tablet */
@media (min-width: 641px) { }

/* Desktop */
@media (min-width: 1025px) { }

/* Large Desktop */
@media (min-width: 1281px) { }
```

## Responsive Utilities

### Display

```svelte
<!-- Скрыть на mobile -->
<div class="hidden-mobile">Desktop only</div>

<!-- Скрыть на desktop -->
<div class="hidden-desktop">Mobile only</div>
```

### Spacing

```svelte
<!-- Compact padding на mobile -->
<div class="responsive-p-compact">
  На mobile: padding 12px
  На desktop: padding 24px
</div>
```

### Typography

```svelte
<!-- Адаптивный заголовок -->
<h1 class="responsive-heading-mobile">
  На mobile: 24px
  На desktop: 36px
</h1>
```

### Grid

```svelte
<!-- Stack на mobile, grid на desktop -->
<div class="responsive-stack">
  <div>Item 1</div>
  <div>Item 2</div>
  <div>Item 3</div>
</div>
```

### Touch Targets

```svelte
<!-- Минимальный размер 44x44px -->
<button class="touch-target">
  <Icon />
</button>
```

### Container

```svelte
<!-- Responsive container -->
<div class="container-responsive">
  <!-- Content -->
</div>
```

### Safe Areas

```svelte
<!-- Для notched devices -->
<div class="safe-area-all">
  <!-- Content with safe area padding -->
</div>
```

## Best Practices

### 1. Кнопки

```svelte
<!-- Mobile: full width, Desktop: auto width -->
<button class="btn btn-primary btn-full-mobile sm:btn-auto">
  Submit
</button>
```

### 2. Формы

```svelte
<!-- Mobile: stack inputs, Desktop: inline -->
<form class="flex flex-col gap-4 sm:flex-row">
  <input type="text" class="flex-1" />
  <button class="btn btn-primary">Submit</button>
</form>
```

### 3. Navigation

```svelte
<!-- Mobile: hamburger menu, Desktop: full nav -->
<nav class="hidden-desktop sm:block">
  <!-- Desktop navigation -->
</nav>
<button class="hidden sm:hidden touch-target">
  <!-- Mobile hamburger icon -->
</button>
```

### 4. Images

```svelte
<!-- Responsive images -->
<img class="img-responsive" src="..." alt="..." />
```

### 5. Cards

```svelte
<!-- Mobile: single column, Desktop: grid -->
<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
  {#each items as item}
    <Card>{item.title}</Card>
  {/each}
</div>
```

## Testing

### Browser DevTools

1. **Chrome DevTools** - Device Mode (Ctrl+Shift+M)
2. **Firefox** - Responsive Design Mode (Ctrl+Shift+M)
3. **Safari** - Responsive Design Mode (Cmd+Opt+R)

### Test Devices

- iPhone SE (375x667)
- iPhone 12/13/14 (390x844)
- iPad (768x1024)
- Desktop (1920x1080)

### Checklist

- [ ] Все интерактивные элементы >= 44x44px
- [ ] Текст читаемый без zoom
- [ ] Горизонтальный скролл отсутствует
- [ ] Формы удобны для заполнения
- [ ] Кнопки легко нажимаются
- [ ] Изображения оптимизированы
- [ ] Навигация интуитивна
- [ ] Safe areas учтены

## Performance

### Image Optimization

```svelte
<!-- Use responsive images -->
<picture>
  <source media="(min-width: 1024px)" srcset="large.jpg" />
  <source media="(min-width: 641px)" srcset="medium.jpg" />
  <img src="small.jpg" alt="..." class="img-responsive" />
</picture>
```

### Lazy Loading

```svelte
<!-- Lazy load images -->
<img loading="lazy" src="..." alt="..." />

<!-- Lazy load components -->
{#if visible}
  <HeavyComponent />
{/if}
```

### Font Loading

```css
/* Use font-display: swap */
@font-face {
  font-family: 'Inter';
  src: url('/fonts/inter.woff2') format('woff2');
  font-display: swap;
}
```

## Accessibility

### Touch Targets

```svelte
<!-- Минимальный размер 44x44px -->
<button class="touch-target">
  <span class="sr-only">Button label</span>
</button>
```

### Focus States

```css
/* Видимый focus indicator */
:focus-visible {
  outline: 2px solid var(--color-border-focus);
  outline-offset: 2px;
}
```

### Screen Reader Only

```svelte
<!-- Скрыть визуально, но доступно для screen readers -->
<span class="sr-only">Screen reader only text</span>
```

## Common Patterns

### Modal on Mobile

```svelte
<Modal size="full" on:close={() => open = false}>
  <!-- Full-screen modal on mobile -->
  <div class="p-4 sm:p-6">
    <!-- Responsive padding -->
  </div>
</Modal>
```

### Bottom Sheet (Mobile)

```svelte
<!-- Slide-up panel for mobile -->
<div class="fixed bottom-0 left-0 right-0 bg-white rounded-t-2xl shadow-lg">
  <div class="p-4">
    <!-- Content -->
  </div>
</div>
```

### Sticky Header

```svelte
<header class="sticky top-0 z-50 bg-white border-b safe-area-top">
  <!-- Sticky header with safe area -->
</header>
```

## Resources

- [Apple Human Interface Guidelines](https://developer.apple.com/design/human-interface-guidelines/designing-for-ios)
- [Material Design](https://material.io/design/responsive-breakpoints)
- [MDN Responsive Design](https://developer.mozilla.org/en-US/docs/Learn/CSS/CSS_layout/Responsive_Design)
- [Web.dev Responsive](https://web.dev/responsive-web-design-basics/)
