# 🚀 Развертывание ForgeBrainStorm на Vercel

## 📋 Содержание

1. [Подготовка](#подготовка)
2. [Настройка Supabase](#настройка-supabase)
3. [Настройка OpenRouter](#настройка-openrouter)
4. [Деплой на Vercel](#деплой-на-vercel)
5. [Переменные окружения](#переменные-окружения)
6. [Проверка](#проверка)
7. [Мониторинг](#мониторинг)

---

## 🔧 Подготовка

### Требования
- ✅ GitHub аккаунт
- ✅ Vercel аккаунт (https://vercel.com)
- ✅ Supabase аккаунт (https://supabase.com)
- ✅ OpenRouter API ключ

### Структура проекта
```
ForgeBrainStorm/
├── frontend/          # SvelteKit приложение
├── mock-server/       # Backend (Node.js + Express)
├── supabase/          # Миграции БД
├── .env.production    # Production переменные
└── vercel.json        # Vercel конфигурация
```

---

## 🗄️ Настройка Supabase

### 1. Создание проекта

1. Перейдите на https://supabase.com
2. Нажмите "New Project"
3. Заполните:
   - **Name**: `forgebrainstorm`
   - **Database Password**: (сохраните securely)
   - **Region**: EU Central (Frankfurt)
   - **Pricing Plan**: Free (для начала)

4. Дождитесь создания проекта (~2 минуты)

### 2. Получение credentials

После создания проекта:

1. Перейдите в **Settings** → **Database**
2. Скопируйте **Connection string**:
   ```
   postgresql://postgres:[PASSWORD]@db.[PROJECT_REF].supabase.co:5432/postgres
   ```

3. Или используйте pooled connection (рекомендуется для Vercel):
   ```
   postgresql://postgres.[PROJECT_REF]:[PASSWORD]@aws-1-eu-central-1.pooler.supabase.com:5432/postgres
   ```

### 3. Применение миграций

#### Вариант A: Через Supabase Dashboard

1. Перейдите в **SQL Editor**
2. Скопируйте содержимое `supabase/migrations/001_initial_schema.sql`
3. Вставьте в редактор
4. Нажмите "Run"

#### Вариант B: Через CLI

```bash
# Установите Supabase CLI
npm install -g supabase

# Войдите
supabase login

# Свяжите с проектом
supabase link --project-ref YOUR_PROJECT_REF

# Примените миграции
supabase db push
```

### 4. Проверка таблиц

Убедитесь что созданы таблицы:
- `users`
- `rooms`
- `leaderboard`
- `sessions`
- `game_history`
- `admin_audit_log`

---

## 🤖 Настройка OpenRouter

### 1. Получение API ключа

1. Перейдите на https://openrouter.ai
2. Зарегистрируйтесь / войдите
3. Перейдите в **Dashboard** → **API Keys**
4. Создайте новый ключ
5. Скопируйте ключ (начинается с `sk-or-v1-...`)

### 2. Проверка баланса

OpenRouter предоставляет бесплатный credit для начала. Проверьте:
- Dashboard → Billing → Credits
- Минимум для работы: $5

### 3. Настройка моделей

Рекомендуемые модели для ForgeBrainStorm:

**Генерация вопросов:**
```
openai/gpt-4o-mini (дешевая и быстрая)
openai/gpt-4o (высокое качество)
anthropic/claude-3.5-sonnet (альтернатива)
```

**Настройка в коде:**
```javascript
// mock-server/ai-providers.js
const DEFAULT_MODEL = 'openai/gpt-4o-mini';
const FALLBACK_MODEL = 'anthropic/claude-3-haiku';
```

---

## 🌐 Деплой на Vercel

### 1. Подготовка репозитория

```bash
# Убедитесь что все изменения закоммичены
git add .
git commit -m "Prepare for Vercel deployment"
git push origin main
```

### 2. Импорт в Vercel

1. Перейдите на https://vercel.com/new
2. Выберите ваш репозиторий `ForgeBrainStorm`
3. Vercel автоматически определит конфигурацию

### 3. Настройка проекта

#### Framework Preset
- **Frontend**: SvelteKit
- **Backend**: Node.js (Express)

#### Build Settings
```
Build Command: cd frontend && npm install && npm run build
Output Directory: frontend/build
Install Command: npm install
```

#### Environment Variables

Добавьте следующие переменные:

```bash
# Database (Supabase)
DATABASE_URL=postgresql://postgres.jeggbvogftxzfmzwaviq:mRVawdQfD2bYMcUf@aws-1-eu-central-1.pooler.supabase.com:5432/postgres

# AI Provider (OpenRouter)
OPENROUTER_API_KEY=sk-or-v1-your-key-here
AI_PROVIDER=openrouter

# Server
NODE_ENV=production
PORT=5000

# Session
SESSION_SECRET=your-super-secret-key-change-this-in-production
SESSION_COOKIE_SECURE=true

# CORS
CORS_ORIGIN=https://forgebrainstorm.vercel.app,http://localhost:5173
```

### 4. Деплой

1. Нажмите "Deploy"
2. Дождитесь завершения (~3-5 минут)
3. Vercel создаст домен: `https://forgebrainstorm-xxx.vercel.app`

### 5. Настройка домена (опционально)

```bash
# Добавить кастомный домен
vercel domains add forgebrainstorm.com

# SSL сертификат добавится автоматически
```

---

## 🔐 Переменные окружения

### Production (.env.production)

```bash
# Database
DATABASE_URL=postgresql://postgres.[PROJECT_REF]:[PASSWORD]@aws-1-eu-central-1.pooler.supabase.com:5432/postgres

# AI Provider
OPENROUTER_API_KEY=sk-or-v1-YOUR_OPENROUTER_API_KEY_HERE
AI_PROVIDER=openrouter

# Server
NODE_ENV=production
PORT=5000

# Session (IMPORTANT: Change this!)
SESSION_SECRET=forgebrainstorm_production_secret_2026_CHANGE_THIS
SESSION_COOKIE_SECURE=true

# CORS (Update with your Vercel domain)
CORS_ORIGIN=https://forgebrainstorm.vercel.app

# WebSocket
WS_PATH=/ws
```

### Локальная разработка (.env.local)

```bash
# Database (Local or Supabase dev)
DATABASE_URL=postgresql://postgres:postgres@localhost:5432/forgebrainstorm

# AI Provider
OPENROUTER_API_KEY=sk-or-v1-your-test-key
AI_PROVIDER=openrouter

# Server
NODE_ENV=development
PORT=5000

# Session
SESSION_SECRET=dev-secret-key
SESSION_COOKIE_SECURE=false

# CORS
CORS_ORIGIN=http://localhost:5173
```

---

## ✅ Проверка

### 1. Проверка Backend

```bash
# Health check
curl https://forgebrainstorm.vercel.app/health

# Ожидаемый ответ:
# {"status":"ok","timestamp":"..."}
```

### 2. Проверка БД

```bash
# Проверка подключения
curl https://forgebrainstorm.vercel.app/api/rooms

# Ожидаемый ответ:
# {"ok":true,"rooms":[...]}
```

### 3. Проверка AI

```bash
# Генерация вопроса
curl -X POST https://forgebrainstorm.vercel.app/api/ai/generate \
  -H "Content-Type: application/json" \
  -d '{"topic":"Космос","mode":"classic"}'

# Ожидаемый ответ:
# {"ok":true,"question":{...}}
```

### 4. Проверка WebSocket

Откройте браузерную консоль:
```javascript
const ws = new WebSocket('wss://forgebrainstorm.vercel.app/ws');
ws.onopen = () => console.log('Connected!');
ws.onmessage = (e) => console.log('Message:', e.data);
```

---

## 📊 Мониторинг

### Vercel Dashboard

1. **Analytics**: Посещения, производительность
2. **Logs**: Runtime логи
3. **Deployments**: История деплоев

### Supabase Dashboard

1. **Database**: Таблицы, queries
2. **Authentication**: Пользователи
3. **Logs**: Database logs

### OpenRouter Dashboard

1. **Usage**: Использование API
2. **Costs**: Расходы
3. **Models**: Статистика по моделям

### Алерты

Настройте алерты для:
- ❌ Ошибки БД
- ❌ Ошибки AI API
- ⚠️ Высокое использование памяти
- ⚠️ Медленные запросы

---

## 🔄 CI/CD Pipeline

### Автоматический деплой

Vercel автоматически деплоит при push в:
- `main` → Production
- Другие ветки → Preview deployments

### Preview Deployments

Каждый PR создает preview deployment:
```
https://forgebrainstorm-git-feature-xxx.vercel.app
```

### Rollback

```bash
# Откат к предыдущему деплою
vercel rollback

# Или через Dashboard
# Deployments → Select → Promote to Production
```

---

## 🎯 Оптимизация

### 1. Database Connection Pooling

Используйте pooled connection для Supabase:
```
postgres://postgres.[PROJECT_REF]:[PASSWORD]@aws-1-eu-central-1.pooler.supabase.com:5432/postgres
```

### 2. AI Caching

Кэшируйте ответы AI для популярных тем:
```javascript
const cache = new Map();

async function generateQuestion(topic) {
    if (cache.has(topic)) {
        return cache.get(topic);
    }
    const result = await openrouter.generate(topic);
    cache.set(topic, result);
    return result;
}
```

### 3. Edge Functions

Используйте Vercel Edge Functions для:
- Быстрых API endpoints
- Middleware
- A/B тестирование

### 4. CDN

Vercel автоматически кэширует статические assets:
- Images
- JavaScript bundles
- CSS files

---

## 🛠️ Troubleshooting

### Проблема: "Cannot connect to database"

**Решение:**
1. Проверьте `DATABASE_URL` в переменных окружения
2. Убедитесь что Supabase проект активен
3. Проверьте пароль в connection string
4. Попробуйте non-pooled connection

### Проблема: "AI generation failed"

**Решение:**
1. Проверьте `OPENROUTER_API_KEY`
2. Убедитесь что есть credits на балансе
3. Проверьте лимиты API
4. Попробуйте другую модель

### Проблема: "WebSocket connection failed"

**Решение:**
1. Проверьте что Vercel поддерживает WebSocket
2. Используйте `wss://` вместо `ws://`
3. Проверьте CORS настройки
4. Проверьте firewall/блокировки

### Проблема: "Build failed"

**Решение:**
1. Проверьте `vercel.json`
2. Убедитесь что все зависимости в `package.json`
3. Проверьте Node.js version
4. Посмотрите build logs в Vercel Dashboard

---

## 📈 Scaling

### Horizontal Scaling

Vercel автоматически масштабирует:
- Serverless Functions
- Static assets
- Edge network

### Database Scaling

Supabase:
- Free tier: 500MB
- Pro: 8GB + read replicas
- Team: Unlimited

### AI Scaling

OpenRouter:
- Rate limits зависят от плана
- Мониторьте usage
- Используйте caching

---

## 🔒 Security Checklist

- [ ] Измените `SESSION_SECRET` на уникальный
- [ ] Включите `SESSION_COOKIE_SECURE=true`
- [ ] Настройте правильный `CORS_ORIGIN`
- [ ] Проверьте Supabase RLS policies
- [ ] Включите 2FA для всех сервисов
- [ ] Регулярно обновляйте зависимости
- [ ] Мониторьте audit log
- [ ] Настройте rate limiting

---

## 📞 Support

### Resources

- **Vercel Docs**: https://vercel.com/docs
- **Supabase Docs**: https://supabase.com/docs
- **OpenRouter Docs**: https://openrouter.ai/docs

### Community

- **GitHub Issues**: https://github.com/ForgeLabHub/ForgeBrainStorm/issues
- **Discord**: (ссылка)

---

**ForgeBrainStorm Production Deployment Guide v1.0**
Готово к production использованию! 🚀
