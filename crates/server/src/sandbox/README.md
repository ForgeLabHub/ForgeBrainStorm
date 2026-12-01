# OpenHands Sandbox Lifecycle Manager

Комплексная система управления lifecycle sandbox окружения для ForgeBrainStorm.

## Обзор

Sandbox Lifecycle Manager обеспечивает:
- **Health Checks** - Kubernetes-style liveness и readiness probes
- **Automatic Recovery** - Автоматическое восстановление при сбоях
- **Metrics Collection** - Сбор метрик в Prometheus формате
- **Status Tracking** - Отслеживание состояния sandbox
- **Watchdog Process** - Фоновый мониторинг и восстановление

## Компоненты

### 1. Health Check Manager

Kubernetes-style health probes:

```rust
use crate::sandbox::HealthCheckManager;

let manager = HealthCheckManager::new("1.0.0");

// Liveness check - процесс жив?
let is_alive = manager.liveness_check().await;

// Readiness check - готов принимать трафик?
let is_ready = manager.readiness_check().await;

// Детальная информация о здоровье
let health = manager.get_health().await;
```

**Отслеживаемые компоненты:**
- Database - подключение к PostgreSQL
- WebSocket - WebSocket сервер
- AI Provider - подключение к AI провайдерам

### 2. Status Manager

Управление состоянием sandbox:

```rust
use crate::sandbox::{StatusManager, SandboxStatus};

let manager = StatusManager::new(100); // история 100 изменений

// Обновить статус
manager.set_status(SandboxStatus::Running, None).await;

// Получить текущий статус
let status = manager.get_status().await;

// Получить полный отчет
let report = manager.get_report().await;
```

**Состояния sandbox:**
- `Initializing` - Запуск
- `Running` - Нормальная работа
- `Degraded` - Некоторые функции недоступны
- `Recovering` - Автоматическое восстановление
- `Stopped` - Остановлен
- `Crashed` - Критический сбой

### 3. Metrics Collector

Сбор метрик в Prometheus формате:

```rust
use crate::sandbox::MetricsCollector;

let collector = MetricsCollector::new();

// Записать подключение
collector.record_connection().await;

// Записать HTTP запрос
collector.record_request(150.0).await; // latency_ms

// Записать ошибку
collector.record_error().await;

// Получить метрики
let metrics = collector.get_metrics().await;
```

**Метрики:**
- Resource usage (CPU, memory)
- Connection counts (active, peak, total)
- Room counts (active, peak, total)
- Request rates and latency
- Error rates
- AI provider metrics

### 4. Watchdog

Фоновый процесс мониторинга:

```rust
use crate::sandbox::{Watchdog, WatchdogConfig};

let config = WatchdogConfig {
    check_interval_secs: 10,
    max_failures: 3,
    restart_cooldown_secs: 60,
    auto_restart: true,
};

let watchdog = Watchdog::new(config, health_manager, status_manager);

// Запустить watchdog
watchdog.start().await;
```

**Функции watchdog:**
- Периодическая проверка здоровья (каждые 10с)
- Автоматическое восстановление при сбоях
- Cooldown между перезапусками
- Логирование всех событий

## HTTP Endpoints

### Health Checks

```bash
# Liveness probe
curl http://localhost:3000/healthz
# Response: {"status":"alive"}

# Readiness probe
curl http://localhost:3000/readyz
# Response: {"status":"ready"}

# Detailed health check
curl http://localhost:3000/health | jq
```

### Status & Metrics

```bash
# Sandbox status report
curl http://localhost:3000/sandbox/status | jq

# Watchdog statistics
curl http://localhost:3000/sandbox/watchdog | jq

# Prometheus metrics
curl http://localhost:3000/metrics
```

## Примеры использования

### Проверка здоровья компонентов

```rust
use crate::sandbox::{ComponentType, HealthStatus};

// Обновить статус компонента
state.health_manager
    .update_component(ComponentType::Database, HealthStatus::Healthy)
    .await;

// Получить детальную информацию
let health = state.health_manager.get_health().await;
println!("Status: {}", health.status);
println!("Uptime: {}s", health.uptime_secs);
```

### Запись метрик

```rust
// Записать подключение
state.metrics_collector.record_connection().await;

// Записать HTTP запрос с latency
state.metrics_collector.record_request(150.0).await;

// Записать AI запрос
state.metrics_collector
    .record_ai_request(500.0, false) // response_time_ms, cache_hit
    .await;
```

### Отслеживание статуса

```rust
use crate::sandbox::SandboxStatus;

// Обновить статус
state.status_manager
    .set_status(SandboxStatus::Running, Some("All systems operational".to_string()))
    .await;

// Получить отчет
let report = state.status_manager.get_report().await;
println!("Current status: {}", report.status);
println!("Total restarts: {}", report.restart_stats.total_restarts);
```

## Мониторинг

### Grafana Dashboard

Рекомендуемые панели:
- Memory usage over time
- Active connections
- Request rate (req/s)
- Error rate (errors/min)
- AI cache hit rate
- Uptime

### Alerts

Рекомендуемые алерты:
- Memory > 80% for 5 minutes
- Error rate > 5% for 2 minutes
- Liveness probe failing
- Readiness probe failing
- Restart count > 3 in 10 minutes

## Prometheus Integration

Метрики доступны в Prometheus формате на `/metrics`:

```prometheus
# HELP sandbox_memory_mb Current memory usage in MB
# TYPE sandbox_memory_mb gauge
sandbox_memory_mb 123.45

# HELP sandbox_active_connections Current active WebSocket connections
# TYPE sandbox_active_connections gauge
sandbox_active_connections 42

# HELP sandbox_requests_total Total HTTP requests
# TYPE sandbox_requests_total counter
sandbox_requests_total 12345

# HELP sandbox_errors_total Total errors
# TYPE sandbox_errors_total counter
sandbox_errors_total 23
```

## Configuration

### Watchdog Configuration

```rust
pub struct WatchdogConfig {
    /// Интервал проверки (секунды)
    pub check_interval_secs: u64,     // Default: 10
    
    /// Максимальное количество сбоев перед перезапуском
    pub max_failures: u32,            // Default: 3
    
    /// Cooldown между перезапусками (секунды)
    pub restart_cooldown_secs: u64,   // Default: 60
    
    /// Автоматический перезапуск
    pub auto_restart: bool,           // Default: true
}
```

## Testing

### Unit Tests

```bash
cargo test -p brainstorm sandbox
```

### Integration Tests

```bash
# Запустить сервер
cargo run

# Проверить health endpoints
curl http://localhost:3000/healthz
curl http://localhost:3000/readyz
curl http://localhost:3000/health
```

## Architecture

```
┌─────────────────────────────────────────────────────────┐
│                   HTTP Server (Axum)                     │
├─────────────────────────────────────────────────────────┤
│  /healthz  │  /readyz  │  /health  │  /metrics          │
└─────────────────────────────────────────────────────────┘
                            │
                            ▼
┌─────────────────────────────────────────────────────────┐
│              Health Check Manager                        │
│  - Liveness probe                                        │
│  - Readiness probe                                       │
│  - Component health tracking                             │
└─────────────────────────────────────────────────────────┘
                            │
                            ▼
┌─────────────────────────────────────────────────────────┐
│              Status Manager                              │
│  - Current status                                        │
│  - Status history                                        │
│  - Restart tracking                                      │
└─────────────────────────────────────────────────────────┘
                            │
                            ▼
┌─────────────────────────────────────────────────────────┐
│              Metrics Collector                           │
│  - Resource metrics                                      │
│  - Connection metrics                                    │
│  - Request metrics                                       │
│  - Error metrics                                         │
└─────────────────────────────────────────────────────────┘
                            │
                            ▼
┌─────────────────────────────────────────────────────────┐
│              Watchdog Process                            │
│  - Periodic health checks                                │
│  - Automatic recovery                                    │
│  - Restart management                                    │
└─────────────────────────────────────────────────────────┘
```

## References

- [ADR-0007: Sandbox Lifecycle Manager](../../../../docs/adr/0007-sandbox-lifecycle-manager.md)
- [Kubernetes Health Checks](https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/)
- [Prometheus Metrics](https://prometheus.io/docs/concepts/data_model/)

## License

MIT
