# ADR-0004: Design System

## Status

Accepted

## Context

ForgeBrainStorm UI использовал эмодзи для иконок в UI chrome (не в чате), что создавало несколько проблем:

1. **Непоследовательный вид** - эмодзи выглядят по-разному на разных ОС и браузерах
2. **Непрофессиональный вид** - эмодзи не соответствуют качеству продукта
3. **Проблемы с доступностью** - screen readers читают эмодзи буквально
4. **Отсутствие дизайн-системы** - нет единого языка дизайна
5. **Хардкод значений** - цвета, размеры, отступы повторяются в разных местах

Пользователь явно запросил:
- Убрать все эмодзи из UI chrome
- Создать дизайн в стиле Linear/Vercel/Stripe
- Mobile-first responsive design
- Профессиональный, чистый вид

## Decision

Создать дизайн-систему ForgeBrainStorm с тремя основными компонентами:

### 1. Design Tokens (`tokens.css`)

CSS переменные для всех визуальных аспектов:

**Цветовая палитра:**
- Primary (brand colors) - blue scale
- Neutral (grays) - neutral scale
- Success, Warning, Error - semantic colors

**Семантические цвета:**
- `--color-bg-primary/secondary/tertiary` - фоны
- `--color-text-primary/secondary/tertiary` - тексты
- `--color-border-primary/secondary` - границы
- `--color-accent-primary/hover/active` - акценты

**Отступы:**
- Space scale: 4px base (0, 1, 2, 3, 4, 5, 6, 8, 10, 12, 16, 20, 24)

**Типографика:**
- Font sizes: xs, sm, base, lg, xl, 2xl, 3xl, 4xl, 5xl
- Font weights: normal, medium, semibold, bold
- Line heights: tight, normal, relaxed

**Border Radius:**
- none, sm, md, lg, xl, 2xl, full

**Shadows:**
- xs, sm, md, lg, xl

**Transitions:**
- fast (150ms), normal (200ms), slow (300ms)

**Dark Mode:**
- Автоматическая поддержка через `prefers-color-scheme`
- Ручная поддержка через класс `.dark`

### 2. UI Components

Базовые переиспользуемые компоненты:

**Button**
- Variants: primary, secondary, ghost, danger
- Sizes: sm, md, lg
- States: disabled, loading

**Card**
- Hoverable cards
- Clickable cards с keyboard support
- Card sections: header, body, footer

**Badge**
- Variants: default, primary, success, warning, error
- Sizes: sm, md

### 3. Icon System

SVG иконки вместо эмодзи:

**Иконки:**
- TargetIcon (замена 🎯)
- UsersIcon (замена 👥)
- TrophyIcon (замена 🏆)
- SparklesIcon (замена ✨)
- ChartIcon (замена 📊)
- SettingsIcon (замена ⚙️)

**Свойства иконок:**
- `size` - размер в пикселях
- `color` - цвет (по умолчанию currentColor)
- `strokeWidth` - толщина линий

**Принципы иконок:**
- Минималистичные, линейные
- Consistent stroke width
- Accessible (aria-hidden)
- Scalable без потери качества

## Consequences

### Positive

✅ **Консистентный вид** - единый язык дизайна во всём приложении
✅ **Профессиональный вид** - соответствует качеству Linear/Vercel/Stripe
✅ **Доступность** - семантические иконки, keyboard navigation, screen reader support
✅ **Переиспользование** - компоненты используются во всём приложении
✅ **Поддержка** - легко изменить дизайн в одном месте
✅ **Dark mode** - автоматическая и ручная поддержка
✅ **Mobile-first** - адаптивный дизайн
✅ **Производительность** - SVG иконки легче эмодзи

### Negative

⚠️ **Миграция** - нужно заменить эмодзи во всех файлах
⚠️ **Обучение** - команда должна изучить дизайн-систему
⚠️ **Размер** - добавляет ~50KB CSS (tokens + components)

### Neutral

➡️ **Tailwind интеграция** - дизайн-система работает вместе с Tailwind
➡️ **PostgreSQL compatibility** - не влияет на backend
➡️ **Browser support** - современные браузеры (CSS variables)

## Implementation

### Структура

```
frontend/src/lib/design-system/
├── tokens.css              # CSS variables
├── Button.svelte           # Button component
├── Card.svelte             # Card component
├── Badge.svelte            # Badge component
├── index.ts                # Exports
├── README.md               # Documentation
└── icons/
    ├── TargetIcon.svelte
    ├── UsersIcon.svelte
    ├── TrophyIcon.svelte
    ├── SparklesIcon.svelte
    ├── ChartIcon.svelte
    └── SettingsIcon.svelte
```

### Миграция

1. **Добавить дизайн-систему**
   - Создать tokens.css
   - Создать компоненты
   - Создать иконки

2. **Обновить app.css**
   - Импортировать tokens.css
   - Сохранить существующие стили

3. **Заменить эмодзи**
   - Найти все эмодзи в UI chrome
   - Заменить на соответствующие иконки
   - НЕ трогать эмодзи в чате (это фича)

4. **Обновить страницы**
   - `+page.svelte` - главная страница
   - `profile/+page.svelte` - профиль
   - `auth/register/+page.svelte` - регистрация
   - Другие страницы по мере необходимости

### Пример миграции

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

## Testing

- [ ] Дизайн-система компилируется
- [ ] Все иконки рендерятся правильно
- [ ] Компоненты работают во всех браузерах
- [ ] Dark mode работает
- [ ] Keyboard navigation работает
- [ ] Screen readers читают иконки правильно
- [ ] Mobile responsiveness проверена

## Alternatives Considered

### Alternative 1: Emoji только

**Pros**: Просто, не нужно создавать иконки
**Cons**: Непрофессионально, непоследовательно, проблемы с доступностью

### Alternative 2: Font Awesome / Heroicons

**Pros**: Большая библиотека иконок, проверено
**Cons**: Зависимость от внешней библиотеки, может не соответствовать стилю

### Alternative 3: Custom SVG sprites

**Pros**: Полный контроль, оптимизировано
**Cons**: Сложнее управлять, нет type safety

**Decision**: Собственная дизайн-система с SVG иконками обеспечивает полный контроль, type safety (TypeScript), и соответствие стилю Linear/Vercel/Stripe.

## Future Work

- [ ] Дополнительные компоненты (Input, Modal, Tooltip, Tabs, Avatar, Alert, Progress, Skeleton)
- [ ] Анимации и transitions
- [ ] Theme customization
- [ ] Storybook для документации компонентов
- [ ] Visual regression tests
- [ ] Accessibility audit
- [ ] Performance optimization

## References

- [Design System README](../../frontend/src/lib/design-system/README.md)
- [Design Tokens](../../frontend/src/lib/design-system/tokens.css)
- [Linear Design](https://linear.app)
- [Vercel Design](https://vercel.com/design)
- [Stripe Design](https://stripe.com/design)
