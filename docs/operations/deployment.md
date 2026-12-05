# Развёртывание

Всё, что нужно в проде, — один статический бинарник `forgebrain`. Он отдаёт HTTP
API, WebSocket и сам веб-клиент (`app.css`, `boot.js`, `/wasm/*`), поэтому
отдельного контейнера с фронтендом и базы данных нет.

## Способы

| Способ | Файл | Комментарий |
| --- | --- | --- |
| Docker Compose (рекомендуется) | `deploy/docker-compose.prod.yml` | два сервиса: рантайм + Caddy (TLS) |
| Локальный стенд | `crates/server/docker-compose.yml` | один сервис на `localhost:8080` |
| Бинарник вручную | `cargo build -p forgebrain-app --release` | нужны `web/` рядом или `FORGEBRAIN_ROOT` |

## Порядок

```bash
cp deploy/.env.production.example deploy/.env.production
# заполнить: DOMAIN, OWNER_PASSWORD (openssl rand -base64 24)
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.production up -d --build
curl -fsS https://<домен>/api/health | python3 -m json.tool
```

Compose падает, если `DOMAIN` или `OWNER_PASSWORD` не заданы (`${VAR:?…}`) — это
защита от развёртывания с пустым паролем владельца.

## Переменные окружения

| Переменная | По умолчанию | Зачем |
| --- | --- | --- |
| `FORGEBRAIN_PORT` | `8787` (`8080` в образе) | порт HTTP + WebSocket |
| `FORGEBRAIN_ROOT` | текущий каталог | где лежат `web/` и `var/` |
| `FORGEBRAIN_DATA` | `$FORGEBRAIN_ROOT/var/forgebrain.json` | файл состояния |
| `FORGEBRAIN_BASE_URL` | `http://localhost:$PORT` | публичный origin; от него считаются cookie и проверка Origin у WebSocket |
| `FORGEBRAIN_TRUST_PROXY` | `0` | брать адрес клиента из последнего `X-Forwarded-For`; включать только за прокси |
| `FORGEBRAIN_OWNER_USERNAME` | `owner` | имя владельца при первом запуске |
| `FORGEBRAIN_OWNER_CODE` | — | одноразовый код владельца (≥ 12 символов) при первом запуске |
| `FORGEBRAIN_OWNER_PASSWORD` | — | алиас `FORGEBRAIN_OWNER_CODE`; именно его задаёт production compose |
| `FORGEBRAIN_ADMIN_CODE` | — | код, регистрация с которым даёт `admin` |
| `FORGEBRAIN_CHEATER_CODE` | — | код, регистрация с которым даёт `cheater` |

`FORGEBRAIN_TRUST_PROXY=1` обязателен в `docker-compose.prod.yml`: без него все
запросы приходят с адреса Caddy и общий лимит входа/регистрации расходуется
всеми игроками сразу. Напрямую выставленный наружу рантайм эту переменную
включать не должен — иначе клиент подделает `X-Forwarded-For` и обойдёт лимит.

`FORGEBRAIN_OWNER_CODE` читается при первом запуске: дальше в
файле лежит только `pbkdf2-sha256$…`-хеш с солью, и переменную можно убрать.

## Перед продом

1. **Ротировать всё, что когда-либо попадало в репозиторий**: см.
   [../security/secrets.md](../security/secrets.md). Пароль владельца в репозитории
   не хранится вообще — только в `deploy/.env.production`, который в `.gitignore`.
2. HTTPS на прокси; `FORGEBRAIN_BASE_URL` должен совпадать с внешним доменом,
   иначе браузер не примет cookie, а WebSocket — Origin.
3. Резервные копии тома `forgebrain-data`: это один JSON-файл, копируется целиком.
   См. [../database/storage.md](../database/storage.md).
4. Один процесс: комнаты живут в памяти. Несколько реплик без общего состояния не
   поддерживаются.

## Проверка после развёртывания

```bash
curl -fsS https://<домен>/api/health | python3 -m json.tool
curl -fsS -o /dev/null -w '%{http_code} %{content_type}\n' https://<домен>/wasm/forgebrain_frontend.wasm
```

Первое должно вернуть `{"ok": true, …}`, второе — `200 application/wasm`. Если
wasm отдаётся как `application/octet-stream`, браузер откажется его
инстанциировать: проверьте, что `web/wasm/forgebrain_frontend.wasm` собран
(`./tools/dev/build_web.sh`) и лежит внутри `FORGEBRAIN_ROOT`.
