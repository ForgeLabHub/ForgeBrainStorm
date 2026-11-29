# ADR-0007: Sandbox Lifecycle Manager

## Status

Accepted

## Context

ForgeBrainStorm runs in a sandboxed environment (OpenHands) that requires lifecycle management:

1. **Health Monitoring**: Need to detect when the sandbox becomes unhealthy
2. **Automatic Recovery**: Automatically restart or recover from failures
3. **Metrics Collection**: Track resource usage and performance metrics
4. **Status Reporting**: Provide visibility into sandbox state for operations

Without proper lifecycle management:
- Failures go undetected until users complain
- Manual intervention required for recovery
- No visibility into resource usage
- Difficult to debug issues

## Decision

Implement a comprehensive Sandbox Lifecycle Manager with four components:

### 1. Health Check Manager (`sandbox/health.rs`)

Kubernetes-style health probes:
- **Liveness probe** (`/healthz`): Is the process alive?
- **Readiness probe** (`/readyz`): Is it ready to accept traffic?
- **Detailed health** (`/health`): Component-level health status

Components tracked:
- Database connection
- WebSocket server
- AI provider connectivity

### 2. Status Manager (`sandbox/status.rs`)

Tracks sandbox lifecycle state:
- `Initializing` - Starting up
- `Running` - Normal operation
- `Degraded` - Some features unavailable
- `Recovering` - Automatic recovery in progress
- `Stopped` - Intentionally stopped
- `Crashed` - Unexpected failure

Features:
- Status history (last 100 changes)
- Restart tracking
- Restart reason tracking
- Uptime tracking

### 3. Metrics Collector (`sandbox/metrics.rs`)

Prometheus-compatible metrics:
- Resource usage (CPU, memory)
- Connection counts (active, peak, total)
- Room counts (active, peak, total)
- Request rates and latency
- Error rates
- AI provider metrics (cache hit rate, response time)

### 4. Watchdog (`sandbox/watchdog.rs`)

Automatic monitoring and recovery:
- Periodic health checks (configurable interval)
- Automatic recovery on failure
- Restart cooldown to prevent loops
- Configurable failure thresholds

### HTTP Endpoints

```
GET /healthz          - Liveness probe (200/503)
GET /readyz           - Readiness probe (200/503)
GET /health           - Detailed health check
GET /sandbox/status   - Full status report
GET /sandbox/watchdog - Watchdog statistics
GET /metrics          - Prometheus metrics
```

## Consequences

### Positive

✅ **Automatic failure detection** - Issues detected within seconds
✅ **Self-healing** - Automatic recovery reduces downtime
✅ **Observability** - Full visibility into sandbox state
✅ **Standard compliance** - Kubernetes-compatible probes
✅ **Metrics integration** - Works with Prometheus/Grafana
✅ **Configurable** - All parameters can be tuned

### Negative

⚠️ **Complexity** - Adds ~500 lines of code
⚠️ **Resource overhead** - Background watchdog process
⚠️ **False positives** - May trigger unnecessary restarts

### Neutral

➡️ **Dependency** - No external dependencies added
➡️ **Performance** - Minimal impact on request latency

## Implementation Details

### Configuration

```rust
pub struct WatchdogConfig {
    pub check_interval_secs: u64,     // Default: 10
    pub max_failures: u32,            // Default: 3
    pub restart_cooldown_secs: u64,   // Default: 60
    pub auto_restart: bool,           // Default: true
}
```

### Health Check Flow

```
Watchdog (every 10s)
    ↓
Check liveness
    ↓
Check readiness
    ↓
If healthy:
    - Reset failure counter
    - Update status to Running
Else:
    - Increment failure counter
    - If failures >= max:
        - Initiate recovery
        - Restart components
        - Record restart event
```

### Metrics Export

Prometheus format:
```
# HELP sandbox_memory_mb Current memory usage in MB
# TYPE sandbox_memory_mb gauge
sandbox_memory_mb 123.45

# HELP sandbox_active_connections Current active WebSocket connections
# TYPE sandbox_active_connections gauge
sandbox_active_connections 42
```

## Testing

### Unit Tests
- Health status transitions
- Status history tracking
- Metrics collection
- Watchdog behavior

### Integration Tests
- End-to-end health check flow
- Recovery scenarios
- Metrics accuracy

### Manual Testing
```bash
# Liveness check
curl http://localhost:3000/healthz

# Readiness check
curl http://localhost:3000/readyz

# Detailed health
curl http://localhost:3000/health | jq

# Prometheus metrics
curl http://localhost:3000/metrics
```

## Monitoring

### Grafana Dashboard

Recommended panels:
- Memory usage over time
- Active connections
- Request rate
- Error rate
- AI cache hit rate
- Uptime

### Alerts

Recommended alerts:
- Memory > 80% for 5 minutes
- Error rate > 5% for 2 minutes
- Liveness probe failing
- Readiness probe failing
- Restart count > 3 in 10 minutes

## Future Enhancements

### Phase 2
- [ ] Add circuit breaker for external services
- [ ] Implement distributed tracing
- [ ] Add custom health check plugins
- [ ] Support multiple watchdog instances

### Phase 3
- [ ] Integrate with external monitoring (Datadog, New Relic)
- [ ] Add predictive failure detection
- [ ] Implement auto-scaling triggers
- [ ] Add resource quota management

## Alternatives Considered

### Alternative 1: Use existing health check libraries

**Pros**: Less code to maintain
**Cons**: May not fit our specific needs, adds dependency

**Decision**: Custom implementation provides full control and fits our architecture

### Alternative 2: Rely on external monitoring only

**Pros**: Simpler codebase
**Cons**: No automatic recovery, external dependency

**Decision**: Self-contained solution with external monitoring integration

### Alternative 3: Use Kubernetes native probes only

**Pros**: Standard approach
**Cons**: Limited to basic liveness/readiness, no detailed metrics

**Decision**: Extended implementation with both K8s compatibility and rich metrics

## References

- [Kubernetes Health Checks](https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/)
- [Prometheus Metrics](https://prometheus.io/docs/concepts/data_model/)
- [Circuit Breaker Pattern](https://martinfowler.com/bliki/CircuitBreaker.html)
