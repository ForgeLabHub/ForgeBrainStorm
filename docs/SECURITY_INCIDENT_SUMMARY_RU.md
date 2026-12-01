# 🚨 КРИТИЧЕСКИЙ ИНЦИДЕНТ БЕЗОПАСНОСТИ — КРАТКАЯ ИНСТРУКЦИЯ

**Дата обнаружения**: 1 декабря 2026 г.  
**Серьёзность**: 🔴 КРИТИЧЕСКИЙ (P0)  
**Статус**: ⚠️ Требуется немедленное действие  

---

## ⚠️ ЧТО ПРОИЗОШЛО

GitGuardian обнаружил, что **строка подключения к PostgreSQL с реальными учётными данными** была опубликована в публичном репозитории GitHub.

### Скомпрометированные данные

**Файл**: `VERCEL_DEPLOYMENT.md` (строка 173)  
**Дата коммита**: 1 декабря 2026 г., 03:48:55 UTC

```
postgresql://postgres.jeggbvogftxzfmzwaviq:mRVawdQfD2bYMcUf@aws-1-eu-central-1.pooler.supabase.com:5432/postgres
```

**Раскрыто**:
- ✅ Хост базы данных
- ✅ Имя пользователя
- 🔴 **Пароль базы данных**: `mRVawdQfD2bYMcUf`

---

## 🔴 НЕМЕДЛЕННЫЕ ДЕЙСТВИЯ (В ТЕЧЕНИЕ 1 ЧАСА)

### 1. СМЕНА ПАРОЛЯ БАЗЫ ДАННЫХ

1. Откройте **Supabase Dashboard**
2. Перейдите в **Settings → Database**
3. Нажмите **Reset database password**
4. Сгенерируйте **новый надёжный пароль** (32+ символов)
5. Скопируйте новый пароль

### 2. ОБНОВЛЕНИЕ ПЕРЕМЕННЫХ ОКРУЖЕНИЯ

**Vercel Dashboard**:
1. Перейдите в **Project Settings → Environment Variables**
2. Обновите `DATABASE_URL` с новым паролем:
   ```
   postgresql://postgres.jeggbvogftxzfmzwaviq:[НОВЫЙ_ПАРОЛЬ]@aws-1-eu-central-1.pooler.supabase.com:5432/postgres
   ```
3. Переразверните приложение

**Локальная разработка**:
1. Обновите `.env.local` с новым `DATABASE_URL`
2. Перезапустите сервер разработки

### 3. ПРОВЕРКА ЛОГОВ ДОСТУПА (В ТЕЧЕНИЕ 24 ЧАСОВ)

В Supabase SQL Editor выполните:

```sql
-- Проверка недавних подключений
SELECT * FROM pg_stat_activity 
WHERE usename = 'postgres.jeggbvogftxzfmzwaviq'
ORDER BY backend_start DESC
LIMIT 50;

-- Проверка несанкционированных пользователей
SELECT * FROM pg_roles 
WHERE rolname NOT LIKE 'pg_%' 
AND rolname NOT LIKE 'supabase_%';
```

### 4. АУДИТ ЦЕЛОСТНОСТИ БАЗЫ ДАННЫХ (В ТЕЧЕНИЕ 24 ЧАСОВ)

```sql
-- Проверка недавних изменений
SELECT count(*) as recent_users 
FROM users 
WHERE updated_at > NOW() - INTERVAL '24 hours';

SELECT count(*) as recent_games 
FROM games 
WHERE created_at > NOW() - INTERVAL '24 hours';

-- Проверка новых администраторов
SELECT * FROM users 
WHERE role = 'admin' 
AND created_at > NOW() - INTERVAL '7 days';
```

---

## ⚠️ ВАЖНОЕ ПРЕДУПРЕЖДЕНИЕ

**Секрет находится в публичной истории git** — даже после удаления его из текущего файла, он остаётся доступным в предыдущих коммитах.

Это означает:
- 🔴 Учётные данные **перманентно скомпрометированы**
- 🔴 Любой, кто клонировал/форкнул репозиторий, имеет доступ
- 🔴 Автоматические сканеры уже могли захватить их

**Единственное решение** — **немедленная ротация пароля**.

---

## ✅ ЧТО УЖЕ СДЕЛАНО В ЭТОМ PR

1. ✅ Удалены реальные учётные данные из `VERCEL_DEPLOYMENT.md`
2. ✅ Заменены на безопасные placeholder'ы
3. ✅ Улучшен `.gitignore` для предотвращения будущих утечек
4. ✅ Создан `.env.example` с безопасными примерами
5. ✅ Создан подробный отчёт `SECURITY_INCIDENT_REPORT.md`

---

## 🔒 ПРЕДОТВРАЩЕНИЕ БУДУЩИХ УТЕЧЕК

### 1. Включите GitHub Secret Scanning

1. Перейдите в **Settings → Code security and analysis**
2. Включите **"Secret scanning"**
3. Включите **"Push protection"**

### 2. Установите pre-commit hooks

```bash
# Установка
pip install pre-commit
pre-commit install

# Проверка существующих файлов
pre-commit run --all-files
```

### 3. Добавьте сканирование в CI/CD

Создайте `.github/workflows/security.yml`:

```yaml
name: Security Scan
on: [push, pull_request]
jobs:
  scan:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v3
      - uses: trufflesecurity/trufflehog@v3
        with:
          path: ./
          base: ${{ github.event.repository.default_branch }}
          head: HEAD
```

---

## 📋 ЧЕКЛИСТ ДЕЙСТВИЙ

### Срочно (в течение 1 часа)

- [ ] **Сменить пароль базы данных в Supabase**
- [ ] Обновить `DATABASE_URL` в Vercel
- [ ] Обновить `.env.local` локально
- [ ] Переразвернуть приложение

### Важно (в течение 24 часов)

- [ ] Проверить логи доступа к базе данных
- [ ] Аудировать целостность данных
- [ ] Проверить наличие несанкционированных изменений
- [ ] Рассмотреть уведомление пользователей (если был взлом)

### Рекомендуется (в течение недели)

- [ ] Включить GitHub Secret Scanning
- [ ] Установить pre-commit hooks
- [ ] Добавить сканирование секретов в CI/CD
- [ ] Провести обучение по безопасности для всех участников

### Долгосрочно (в течение месяца)

- [ ] Внедрить систему управления секретами
- [ ] Настроить регулярные аудиты безопасности
- [ ] Создать политику управления секретами
- [ ] Провести полный security audit

---

## 📞 ПОДДЕРЖКА

Если вам нужна помощь:

1. **Supabase Support**: https://supabase.com/support
2. **GitHub Security**: https://docs.github.com/en/code-security
3. **Полный отчёт**: `SECURITY_INCIDENT_REPORT.md`

---

## 🔗 ССЫЛКИ

- **PR с исправлением**: https://github.com/ForgeLabHub/ForgeBrainStorm/pull/59
- **Полный отчёт**: `SECURITY_INCIDENT_REPORT.md`
- **Supabase Security**: https://supabase.com/docs/guides/database/security
- **GitGuardian**: https://dashboard.gitguardian.com/

---

## ⚡ ПРИОРИТЕТ

**Этот PR должен быть смержен НЕМЕДЛЕННО** — он удаляет открытые учётные данные из текущей кодовой базы.

Однако, **мердж этого PR НЕ решает корневую проблему** — секрет всё ещё в истории git. Владелец репозитория **ОБЯЗАН сменить пароль базы данных** для защиты системы.

---

**⚠️ ВАЖНО**: Это критический инцидент безопасности. Пожалуйста, смените учётные данные немедленно и ознакомьтесь с полным отчётом об инциденте.

---

**Дата создания**: 1 декабря 2026 г.  
**Статус**: ⚠️ Ожидает ротации пароля владельцем
