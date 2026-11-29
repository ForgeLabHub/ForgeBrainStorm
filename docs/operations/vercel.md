# Vercel + внешний API

Фронтенд можно отдать с Vercel, но бэкенд остаётся отдельным процессом: комнаты,
таймеры и WebSocket живут в памяти `brainstorm`, а серверless-функции Vercel
не держат долгие соединения и не гарантируют один и тот же инстанс между
запросами. Поэтому схема такая:

```
браузер ──HTTPS──> Vercel (SvelteKit, adapter-vercel)
       └─HTTPS/WSS─> Rust API (Fly.io / Render / VPS / docker compose) ──> PostgreSQL
```

## 1. Поднять API

```bash
ENV=production \
SECRET_KEY=<32+ символов> \
DATABASE_URL=postgres://… \
OPENROUTER_API_KEY=<ключ> \
CORS_ORIGINS=https://<проект>.vercel.app \
SESSION_COOKIE_SECURE=true \
SESSION_COOKIE_SAMESITE=none \
cargo run --release
```

* `CORS_ORIGINS` — точный список origin'ов фронтенда через запятую, без `*`
  (в production `*` запрещён валидацией конфига).
* `SESSION_COOKIE_SAMESITE`:
  * `strict` (по умолчанию) — когда фронт и API на поддоменах одного домена
    (`app.example.com` + `api.example.com`). Так безопаснее, и это лучший вариант.
  * `none` — когда фронт на `*.vercel.app`, а API на другом сайте. Браузер иначе
    не отправит cookie сессии, и вход будет «слетать». Требует
    `SESSION_COOKIE_SECURE=true` и HTTPS. `none` не работает, если браузер
    блокирует сторонние cookie — поэтому для продакшена лучше свой домен.
* Одна реплика API: комнаты и планировщик не разделяются между процессами.

## 2. Собрать фронтенд под Vercel

Vercel сам ставит `VERCEL=1`, и `frontend/svelte.config.js` переключается на
`@sveltejs/adapter-vercel`; локально и в Docker остаётся `adapter-node`.

Настройки проекта в Vercel:

| Параметр | Значение |
| --- | --- |
| Root Directory | `frontend` |
| Framework Preset | SvelteKit |
| Build Command | `npm run build` (по умолчанию) |
| Install Command | `npm ci` |

Переменные окружения (Build-time, их подставляет Vite):

| Переменная | Пример |
| --- | --- |
| `VITE_API_URL` | `https://api.example.com` |
| `VITE_WS_URL` | `wss://api.example.com/ws` |

Без `VITE_API_URL` фронтенд обращается к своему origin (`/api/...`) — это
вариант для docker compose, где Caddy проксирует и API, и WebSocket.

## 3. Деплой

```bash
cd frontend
npx vercel link      # выбрать проект, Root Directory = frontend
npx vercel --prod
```

Или подключить Git-репозиторий в дашборде: дальше каждый push в `main`
собирает прод, пул-реквесты получают preview-деплой.

## Проверка

1. `curl -s https://<api>/health` — API живой.
2. Открыть `https://<проект>.vercel.app`, зарегистрироваться: если после
   регистрации профиль снова «Войти», значит cookie не доходит — проверьте
   `CORS_ORIGINS`, `SESSION_COOKIE_SAMESITE` и `SESSION_COOKIE_SECURE`.
3. Создать комнату, зайти вторым браузером по коду: без WebSocket игра
   застрянет на «Подключение» — проверьте `VITE_WS_URL`.
