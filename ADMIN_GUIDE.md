# ForgeBrainStorm - Admin Panel Guide

## 🎯 Обзор

Полноценная админ-панель для управления игровыми комнатами, пользователями и мониторинга системы.

## 🔐 Доступ

**Админ аккаунт:**
- Username: `admin`
- Password: `admin123456789`

**Секретные пароли:**
- код из `SECRET_ROLE_CODES` в `.env` - получить роль админа при регистрации

## 📋 Возможности админа

### 1. Управление комнатами

#### Просмотр всех комнат
```bash
GET /api/admin/rooms
```
Показывает все комнаты с полной информацией о игроках, состоянии, настройках.

#### Детали комнаты
```bash
GET /api/admin/rooms/:code
```
Полная информация о конкретной комнате включая WebSocket состояние.

#### Присоединиться к комнате
```bash
POST /api/admin/rooms/:code/join
Body: { "as_spectator": false }
```
Админ может присоединиться к любой комнате как игрок или наблюдатель.

#### Покинуть комнату
```bash
POST /api/admin/rooms/:code/leave
```

#### Забрать хоста
```bash
POST /api/admin/rooms/:code/take-host
```
Админ становится хостом комнаты и получает полный контроль.

### 2. Изменение настроек комнаты

#### Изменить тему
```bash
PUT /api/admin/rooms/:code/topic
Body: { "topic": "Новая тема" }
```

#### Изменить режим игры
```bash
PUT /api/admin/rooms/:code/mode
Body: { "mode": "classic" | "ffa" | "lives" | "blitz" | "team" | "coop" }
```

#### Изменить AI провайдер
```bash
PUT /api/admin/rooms/:code/ai-provider
Body: { "provider": "openrouter" | "openai" | "anthropic" | "ollama" }
```

### 3. Управление игроками

#### Выгнать игрока
```bash
POST /api/admin/rooms/:code/kick
Body: { "player_id": "..." } или { "player_name": "..." }
```

#### Заглушить игрока
```bash
POST /api/admin/rooms/:code/mute
Body: { "player_id": "..." }
```

#### Разблокировать игрока
```bash
POST /api/admin/rooms/:code/unmute
Body: { "player_id": "..." }
```

#### Изменить счет игрока
```bash
POST /api/admin/rooms/:code/change-score
Body: { "player_id": "...", "score_delta": 100 }
```

### 4. Управление игрой

#### Принудительно начать игру
```bash
POST /api/admin/rooms/:code/start-game
```

#### Принудительно завершить игру
```bash
POST /api/admin/rooms/:code/end-game
```

#### Сбросить комнату
```bash
POST /api/admin/rooms/:code/reset
```
Сбрасывает всех игроков в начальное состояние.

#### Закрыть комнату
```bash
DELETE /api/admin/rooms/:code
```
Полностью удаляет комнату.

### 5. Управление пользователями

#### Список всех пользователей
```bash
GET /api/admin/users
```

#### Изменить роль пользователя
```bash
PUT /api/admin/users/:id/role
Body: { "role": "player" | "cheater" | "admin" }
```

#### Удалить пользователя
```bash
DELETE /api/admin/users/:id
```

### 6. Мониторинг

#### Лог действий админов
```bash
GET /api/admin/audit-log?limit=100&offset=0
```

#### Статистика системы
```bash
GET /api/admin/stats
```
Показывает:
- Общее количество пользователей
- Количество комнат
- Активные комнаты
- Активные сессии
- Записи в логе аудита

## 🎮 Использование через UI

### Способ 1: Через комнату
1. Войдите как админ
2. Откройте любую комнату через `/room/:code`
3. Используйте панель админа в интерфейсе
4. Админ может быть в комнате и использовать админку одновременно

### Способ 2: Через API
Используйте curl или Postman для прямого взаимодействия с API.

### Способ 3: Через браузерную консоль
```javascript
// Присоединиться к комнате
fetch('/api/admin/rooms/ABC123/join', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    credentials: 'include',
    body: JSON.stringify({ as_spectator: false })
});

// Забрать хоста
fetch('/api/admin/rooms/ABC123/take-host', {
    method: 'POST',
    credentials: 'include'
});
```

## 🔍 Примеры использования

### Сценарий 1: Модерация игры
```bash
# 1. Войти в комнату как админ
POST /api/admin/rooms/ABC123/join
{ "as_spectator": false }

# 2. Забрать контроль хоста
POST /api/admin/rooms/ABC123/take-host

# 3. Выгнать читера
POST /api/admin/rooms/ABC123/kick
{ "player_name": "cheater123" }

# 4. Изменить тему на более сложную
PUT /api/admin/rooms/ABC123/topic
{ "topic": "Квантовая физика" }

# 5. Начать игру
POST /api/admin/rooms/ABC123/start-game
```

### Сценарий 2: Исправление бага
```bash
# 1. Посмотреть состояние комнаты
GET /api/admin/rooms/ABC123

# 2. Сбросить комнату
POST /api/admin/rooms/ABC123/reset

# 3. Изменить настройки
PUT /api/admin/rooms/ABC123/mode
{ "mode": "classic" }

# 4. Проверить что всё ок
GET /api/admin/rooms/ABC123
```

### Сценарий 3: Массовые действия
```bash
# Получить все комнаты
GET /api/admin/rooms

# Закрыть все пустые комнаты
rooms.forEach(room => {
    if (room.players_count === 0) {
        DELETE /api/admin/rooms/${room.code}
    }
});
```

## 📊 Аудит лог

Все действия админов логируются в таблицу `admin_audit_log`:
- ID админа
- Username админа
- Действие
- Тип цели (room/user/player)
- ID цели
- Имя цели
- Детали (JSON)
- IP адрес
- Временная метка

## 🔒 Безопасность

- Все админские endpoints требуют роль `admin`
- Все действия логируются
- Невозможно удалить себя
- Невозможно понизить роль последнего суперадмина
- Секретные пароли работают только при регистрации

## 🚀 Продвинутые возможности

### Автоматическая модерация
```javascript
// Мониторить комнаты на подозрительную активность
setInterval(async () => {
    const rooms = await fetch('/api/admin/rooms').then(r => r.json());
    rooms.rooms.forEach(room => {
        // Проверить на аномалии
        if (room.players_count > room.max_players) {
            // Логировать и уведомить
            console.warn(`Room ${room.code} over capacity!`);
        }
    });
}, 60000);
```

### Массовое управление
```javascript
// Сбросить все зависшие игры
const rooms = await fetch('/api/admin/rooms').then(r => r.json());
rooms.rooms.forEach(room => {
    if (room.state === 'playing' && room.players_count < 2) {
        fetch(`/api/admin/rooms/${room.code}/reset`, {
            method: 'POST',
            credentials: 'include'
        });
    }
});
```

### Статистика в реальном времени
```javascript
// Получить статистику каждые 10 секунд
setInterval(async () => {
    const stats = await fetch('/api/admin/stats').then(r => r.json());
    console.log('Active rooms:', stats.stats.active_rooms);
    console.log('Total users:', stats.stats.total_users);
}, 10000);
```

## 🎨 Интеграция с UI

Админ-панель интегрирована в игровой интерфейс:
- Иконка щита в шапке комнаты (только для админов)
- Быстрые действия через контекстное меню игроков
- Модальные окна для сложных операций
- Уведомления о действиях других админов

## 📝 Лучшие практики

1. **Всегда логируйте важные действия** - используйте audit log
2. **Предупреждайте игроков** - перед киком или баном
3. **Проверяйте дважды** - перед удалением комнат или пользователей
4. **Используйте наблюдателей** - для мониторинга без вмешательства
5. **Тестируйте в dev** - перед применением в production

## 🆘 Поддержка

При возникновении проблем:
1. Проверьте audit log
2. Проверьте статус комнаты
3. Проверьте права доступа
4. Обратитесь к суперадмину

---

**ForgeBrainStorm Admin Panel v1.0**
Полный контроль над игровой платформой.
