# ForgeBrainStorm Deployment Guide

Complete guide for deploying ForgeBrainStorm to production.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Architecture Overview](#architecture-overview)
- [Local Development](#local-development)
- [Docker Deployment](#docker-deployment)
- [Production Deployment](#production-deployment)
- [Database Setup](#database-setup)
- [Configuration](#configuration)
- [Monitoring & Health Checks](#monitoring--health-checks)
- [Security Checklist](#security-checklist)
- [Troubleshooting](#troubleshooting)

---

## Prerequisites

### System Requirements

**Minimum:**
- CPU: 2 cores
- RAM: 4 GB
- Disk: 20 GB
- OS: Linux (Ubuntu 22.04+ recommended)

**Recommended:**
- CPU: 4+ cores
- RAM: 8+ GB
- Disk: 50+ GB SSD
- OS: Linux (Ubuntu 22.04+)

### Required Software

**For bare metal deployment:**
- Rust 1.89+ (https://rustup.rs/)
- Node.js 20+ (https://nodejs.org/)
- PostgreSQL 16+ (https://www.postgresql.org/)
- Git

**For Docker deployment:**
- Docker 24+ (https://docs.docker.com/get-docker/)
- Docker Compose 2.20+ (https://docs.docker.com/compose/)

### Optional Services

- **AI Providers**: OpenAI, Anthropic, or local Ollama
- **Redis**: For caching (optional, improves performance)
- **Prometheus**: For metrics collection
- **Grafana**: For monitoring dashboards

---

## Architecture Overview

```
┌─────────────────────────────────────────────────────────┐
│                    Load Balancer                         │
│                   (Nginx / Caddy)                        │
└────────────────┬────────────────────────────────────────┘
                 │
        ┌────────┴────────┐
        │                 │
┌───────▼──────┐  ┌──────▼───────┐
│  Frontend    │  │   Backend    │
│  (SvelteKit) │  │   (Rust)     │
│  Port 3001   │  │   Port 3000  │
└──────────────┘  └──────┬───────┘
                         │
                ┌────────┴────────┐
                │                 │
        ┌───────▼──────┐  ┌──────▼───────┐
        │  PostgreSQL  │  │    Redis     │
        │   Port 5432  │  │  Port 6379   │
        └──────────────┘  └──────────────┘
```

### Components

1. **Frontend** (SvelteKit)
   - Static assets + SSR
   - WebSocket client
   - Port: 3001

2. **Backend** (Rust + Axum)
   - REST API
   - WebSocket server
   - Game logic
   - Port: 3000

3. **Database** (PostgreSQL)
   - User data
   - Game history
   - Leaderboards
   - Port: 5432

4. **Cache** (Redis) - Optional
   - Session cache
   - AI response cache
   - Port: 6379

---

## Local Development

### 1. Clone Repository

```bash
git clone https://github.com/ForgeLabHub/ForgeBrainStorm.git
cd ForgeBrainStorm
```

### 2. Setup Database

```bash
# Install PostgreSQL 16+
sudo apt update
sudo apt install postgresql-16

# Create database and user
sudo -u postgres psql
```

```sql
CREATE USER brainstorm WITH PASSWORD 'your_secure_password';
CREATE DATABASE brainstorm OWNER brainstorm;
GRANT ALL PRIVILEGES ON DATABASE brainstorm TO brainstorm;
\q
```

### 3. Run Migrations

```bash
# Install sqlx-cli
cargo install sqlx-cli

# Run migrations
cd crates/server
sqlx database setup
sqlx migrate run
```

### 4. Configure Environment

Create `.env` file in project root:

```bash
# Database
DATABASE_URL="postgres://brainstorm:your_secure_password@localhost:5432/brainstorm"

# Server
LISTEN_ADDR="0.0.0.0:3000"
RUST_LOG="info"
ENVIRONMENT="development"

# Session
SESSION_SECRET="your_random_secret_key_here"
SESSION_COOKIE_SECURE="false"

# AI Providers (optional)
OPENAI_API_KEY="sk-..."
ANTHROPIC_API_KEY="sk-ant-..."

# First owner: either set OWNER_CODE for the first registration/sign-in (clear it
# afterwards), or promote the account from a shell with
#   psql "$DATABASE_URL" -c "UPDATE users SET role='owner' WHERE username='<name>'"
# From then on the owner assigns roles in /admin (see docs/roles.md).
# OWNER_CODE=
```

### 5. Build and Run Backend

```bash
# Build release version
cargo build --release

# Run server
cargo run --release
```

Server will start on `http://localhost:3000`

### 6. Build and Run Frontend

```bash
cd frontend

# Install dependencies
npm install

# Development mode
npm run dev
```

Frontend will start on `http://localhost:5173`

### 7. Access Application

- Frontend: http://localhost:5173
- Backend API: http://localhost:3000
- Health check: http://localhost:3000/healthz

---

## Docker Deployment

### 1. Create docker-compose.yml

```yaml
version: '3.8'

services:
  postgres:
    image: postgres:16-alpine
    environment:
      POSTGRES_USER: brainstorm
      POSTGRES_PASSWORD: ${DB_PASSWORD}
      POSTGRES_DB: brainstorm
    volumes:
      - postgres_data:/var/lib/postgresql/data
    ports:
      - "5432:5432"
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U brainstorm"]
      interval: 10s
      timeout: 5s
      retries: 5

  redis:
    image: redis:7-alpine
    ports:
      - "6379:6379"
    volumes:
      - redis_data:/data
    healthcheck:
      test: ["CMD", "redis-cli", "ping"]
      interval: 10s
      timeout: 5s
      retries: 5

  backend:
    build:
      context: .
      dockerfile: Dockerfile.backend
    environment:
      DATABASE_URL: postgres://brainstorm:${DB_PASSWORD}@postgres:5432/brainstorm
      REDIS_URL: redis://redis:6379
      LISTEN_ADDR: 0.0.0.0:3000
      RUST_LOG: info
      ENVIRONMENT: production
      SESSION_SECRET: ${SESSION_SECRET}
      SESSION_COOKIE_SECURE: "true"
      OPENAI_API_KEY: ${OPENAI_API_KEY}
    ports:
      - "3000:3000"
    depends_on:
      postgres:
        condition: service_healthy
      redis:
        condition: service_healthy
    healthcheck:
      test: ["CMD", "curl", "-f", "http://localhost:3000/healthz"]
      interval: 30s
      timeout: 10s
      retries: 3

  frontend:
    build:
      context: ./frontend
      dockerfile: Dockerfile
    environment:
      PUBLIC_API_URL: http://localhost:3000
      PUBLIC_WS_URL: ws://localhost:3000/ws
    ports:
      - "3001:3000"
    depends_on:
      - backend

  nginx:
    image: nginx:alpine
    volumes:
      - ./nginx.conf:/etc/nginx/nginx.conf:ro
    ports:
      - "80:80"
      - "443:443"
    depends_on:
      - backend
      - frontend

volumes:
  postgres_data:
  redis_data:
```

### 2. Create Dockerfile.backend

```dockerfile
# Build stage
FROM rust:1.89-alpine AS builder

WORKDIR /app

# Install dependencies
RUN apk add --no-cache musl-dev postgresql-dev

# Copy workspace
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

# Build release
RUN cargo build --release --package brainstorm

# Runtime stage
FROM alpine:3.19

WORKDIR /app

# Install runtime dependencies
RUN apk add --no-cache ca-certificates postgresql-client

# Copy binary
COPY --from=builder /app/target/release/brainstorm /app/brainstorm
COPY --from=builder /app/crates/server/migrations /app/migrations

# Expose port
EXPOSE 3000

# Health check
HEALTHCHECK --interval=30s --timeout=10s --retries=3 \
  CMD curl -f http://localhost:3000/healthz || exit 1

# Run
CMD ["/app/brainstorm"]
```

### 3. Create nginx.conf

```nginx
events {
    worker_connections 1024;
}

http {
    upstream backend {
        server backend:3000;
    }

    upstream frontend {
        server frontend:3000;
    }

    # Rate limiting
    limit_req_zone $binary_remote_addr zone=api:10m rate=10r/s;
    limit_req_zone $binary_remote_addr zone=auth:10m rate=1r/s;

    server {
        listen 80;
        server_name your-domain.com;

        # Redirect to HTTPS
        return 301 https://$server_name$request_uri;
    }

    server {
        listen 443 ssl http2;
        server_name your-domain.com;

        # SSL configuration
        ssl_certificate /etc/letsencrypt/live/your-domain.com/fullchain.pem;
        ssl_certificate_key /etc/letsencrypt/live/your-domain.com/privkey.pem;
        ssl_protocols TLSv1.2 TLSv1.3;
        ssl_ciphers HIGH:!aNULL:!MD5;

        # Security headers
        add_header X-Frame-Options "DENY" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-XSS-Protection "1; mode=block" always;
        add_header Strict-Transport-Security "max-age=31536000; includeSubDomains" always;

        # API routes
        location /api/ {
            limit_req zone=api burst=20 nodelay;
            proxy_pass http://backend;
            proxy_set_header Host $host;
            proxy_set_header X-Real-IP $remote_addr;
            proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
            proxy_set_header X-Forwarded-Proto $scheme;
        }

        # Auth routes (stricter rate limit)
        location /api/auth/ {
            limit_req zone=auth burst=5 nodelay;
            proxy_pass http://backend;
            proxy_set_header Host $host;
            proxy_set_header X-Real-IP $remote_addr;
            proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
            proxy_set_header X-Forwarded-Proto $scheme;
        }

        # WebSocket
        location /ws {
            proxy_pass http://backend;
            proxy_http_version 1.1;
            proxy_set_header Upgrade $http_upgrade;
            proxy_set_header Connection "upgrade";
            proxy_set_header Host $host;
            proxy_set_header X-Real-IP $remote_addr;
            proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
            proxy_set_header X-Forwarded-Proto $scheme;
            proxy_read_timeout 86400;
        }

        # Health checks
        location /healthz {
            proxy_pass http://backend;
        }

        location /readyz {
            proxy_pass http://backend;
        }

        location /health {
            proxy_pass http://backend;
        }

        # Frontend
        location / {
            proxy_pass http://frontend;
            proxy_set_header Host $host;
            proxy_set_header X-Real-IP $remote_addr;
            proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
            proxy_set_header X-Forwarded-Proto $scheme;
        }
    }
}
```

### 4. Create .env file

```bash
# Database
DB_PASSWORD=your_secure_password_here

# Session
SESSION_SECRET=your_random_secret_key_here

# AI Providers (optional)
OPENAI_API_KEY=sk-...
ANTHROPIC_API_KEY=sk-ant-...
```

### 5. Deploy

```bash
# Build and start
docker-compose up -d --build

# Check status
docker-compose ps

# View logs
docker-compose logs -f

# Stop
docker-compose down
```

---

## Production Deployment

### Option 1: Bare Metal (Recommended for performance)

#### 1. Install Dependencies

```bash
# Update system
sudo apt update && sudo apt upgrade -y

# Install Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source $HOME/.cargo/env

# Install Node.js
curl -fsSL https://deb.nodesource.com/setup_20.x | sudo -E bash -
sudo apt install -y nodejs

# Install PostgreSQL
sudo apt install -y postgresql-16

# Install Redis
sudo apt install -y redis-server

# Install Nginx
sudo apt install -y nginx
```

#### 2. Setup Database

```bash
# Create database
sudo -u postgres psql <<EOF
CREATE USER brainstorm WITH PASSWORD 'your_secure_password';
CREATE DATABASE brainstorm OWNER brainstorm;
GRANT ALL PRIVILEGES ON DATABASE brainstorm TO brainstorm;
EOF

# Run migrations
cd /opt/ForgeBrainStorm/crates/server
sqlx database setup
sqlx migrate run
```

#### 3. Build Application

```bash
# Build backend
cd /opt/ForgeBrainStorm
cargo build --release

# Build frontend
cd frontend
npm ci
npm run build
```

#### 4. Create Systemd Services

**Backend service** (`/etc/systemd/system/brainstorm-backend.service`):

```ini
[Unit]
Description=ForgeBrainStorm Backend
After=network.target postgresql.service redis.service

[Service]
Type=simple
User=www-data
WorkingDirectory=/opt/ForgeBrainStorm
ExecStart=/opt/ForgeBrainStorm/target/release/brainstorm
Restart=always
RestartSec=10
Environment=DATABASE_URL=postgres://brainstorm:your_secure_password@localhost:5432/brainstorm
Environment=REDIS_URL=redis://localhost:6379
Environment=LISTEN_ADDR=0.0.0.0:3000
Environment=RUST_LOG=info
Environment=ENVIRONMENT=production
Environment=SESSION_SECRET=your_secret_here
Environment=SESSION_COOKIE_SECURE=true

[Install]
WantedBy=multi-user.target
```

**Frontend service** (`/etc/systemd/system/brainstorm-frontend.service`):

```ini
[Unit]
Description=ForgeBrainStorm Frontend
After=network.target

[Service]
Type=simple
User=www-data
WorkingDirectory=/opt/ForgeBrainStorm/frontend
ExecStart=/usr/bin/node build/index.js
Restart=always
RestartSec=10
Environment=PORT=3001
Environment=PUBLIC_API_URL=http://localhost:3000
Environment=PUBLIC_WS_URL=ws://localhost:3000/ws

[Install]
WantedBy=multi-user.target
```

#### 5. Configure Nginx

```bash
# Copy nginx config
sudo cp nginx.conf /etc/nginx/nginx.conf

# Test configuration
sudo nginx -t

# Reload nginx
sudo systemctl reload nginx
```

#### 6. Start Services

```bash
# Enable and start backend
sudo systemctl enable brainstorm-backend
sudo systemctl start brainstorm-backend

# Enable and start frontend
sudo systemctl enable brainstorm-frontend
sudo systemctl start brainstorm-frontend

# Check status
sudo systemctl status brainstorm-backend
sudo systemctl status brainstorm-frontend
```

### Option 2: Docker (Recommended for simplicity)

Follow the [Docker Deployment](#docker-deployment) section above.

---

## Database Setup

### Initial Setup

```bash
# Create database
sudo -u postgres psql
```

```sql
CREATE USER brainstorm WITH PASSWORD 'your_secure_password';
CREATE DATABASE brainstorm OWNER brainstorm;
GRANT ALL PRIVILEGES ON DATABASE brainstorm TO brainstorm;
\q
```

### Run Migrations

```bash
cd crates/server
sqlx database setup
sqlx migrate run
```

### Backup

```bash
# Create backup
pg_dump -U brainstorm -h localhost brainstorm > backup_$(date +%Y%m%d_%H%M%S).sql

# Restore backup
psql -U brainstorm -h localhost brainstorm < backup_20260128_120000.sql
```

### Optimization

```sql
-- Analyze tables
ANALYZE;

-- Create indexes (already done by migrations)
CREATE INDEX IF NOT EXISTS idx_users_username ON users(lower(username));
CREATE INDEX IF NOT EXISTS idx_sessions_user_id ON sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_leaderboard_total_score ON leaderboard(total_score DESC);
```

---

## Configuration

### Environment Variables

| Variable | Required | Default | Description |
|----------|----------|---------|-------------|
| `DATABASE_URL` | Yes | - | PostgreSQL connection string |
| `REDIS_URL` | No | - | Redis connection string |
| `LISTEN_ADDR` | No | `0.0.0.0:3000` | Server bind address |
| `RUST_LOG` | No | `info` | Log level (trace, debug, info, warn, error) |
| `ENVIRONMENT` | No | `development` | Environment (development, production) |
| `SESSION_SECRET` | Yes | - | Secret key for session signing |
| `SESSION_COOKIE_SECURE` | No | `true` | Require HTTPS for session cookie |
| `OPENAI_API_KEY` | No | - | OpenAI API key |
| `ANTHROPIC_API_KEY` | No | - | Anthropic API key |
| `ROOM_LOOKUP_RATE_LIMIT` | No | `30` | Room-code lookups per client per window |

### Configuration File

Create `config/production.toml`:

```toml
[server]
listen_addr = "0.0.0.0:3000"
environment = "production"

[database]
url = "postgres://brainstorm:password@localhost:5432/brainstorm"
max_connections = 100

[session]
secret = "your_secret_here"
cookie_secure = true
cookie_max_age = 86400  # 24 hours

[ai]
default_provider = "openai"
cache_ttl = 3600  # 1 hour

[ai.providers.openai]
api_key = "sk-..."
model = "gpt-4"
max_tokens = 4000

[ai.providers.anthropic]
api_key = "sk-ant-..."
model = "claude-3-opus-20240229"
max_tokens = 4000

[security]
rate_limit_requests = 100
rate_limit_window = 60
csrf_enabled = true
```

---

## Monitoring & Health Checks

### Health Endpoints

```bash
# Liveness probe
curl http://localhost:3000/healthz

# Readiness probe
curl http://localhost:3000/readyz

# Detailed health
curl http://localhost:3000/health

# Prometheus metrics
curl http://localhost:3000/metrics
```

### Prometheus Setup

Add to `prometheus.yml`:

```yaml
scrape_configs:
  - job_name: 'forgebrainstorm'
    static_configs:
      - targets: ['localhost:3000']
    metrics_path: '/metrics'
    scrape_interval: 15s
```

### Grafana Dashboards

Import dashboard ID: 1860 (Node Exporter) and create custom panels:

- Active WebSocket connections
- Active game rooms
- Request rate
- Error rate
- Response time
- Memory usage
- CPU usage

### Log Management

```bash
# View backend logs
journalctl -u brainstorm-backend -f

# View frontend logs
journalctl -u brainstorm-frontend -f

# View nginx logs
sudo tail -f /var/log/nginx/access.log
sudo tail -f /var/log/nginx/error.log
```

---

## Security Checklist

### Before Production Deployment

- [ ] Change default passwords
- [ ] Set strong `SESSION_SECRET`
- [ ] Enable `SESSION_COOKIE_SECURE=true`
- [ ] Configure HTTPS/SSL
- [ ] Set up firewall (UFW/iptables)
- [ ] Enable fail2ban
- [ ] Configure rate limiting
- [ ] Set up automated backups
- [ ] Enable security headers (CSP, HSTS, etc.)
- [ ] Configure CORS properly
- [ ] Review admin access controls
- [ ] Set up monitoring and alerts
- [ ] Test health check endpoints
- [ ] Configure log rotation
- [ ] Disable debug mode
- [ ] Remove development dependencies

### Firewall Configuration

```bash
# Allow SSH
sudo ufw allow 22/tcp

# Allow HTTP/HTTPS
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp

# Allow PostgreSQL (only from localhost)
sudo ufw allow from 127.0.0.1 to any port 5432

# Allow Redis (only from localhost)
sudo ufw allow from 127.0.0.1 to any port 6379

# Enable firewall
sudo ufw enable
```

### SSL/TLS Configuration

```bash
# Install Certbot
sudo apt install certbot python3-certbot-nginx

# Get certificate
sudo certbot --nginx -d your-domain.com

# Auto-renewal
sudo certbot renew --dry-run
```

---

## Troubleshooting

### Common Issues

#### Database Connection Failed

```bash
# Check PostgreSQL status
sudo systemctl status postgresql

# Check connection
psql -U brainstorm -h localhost -d brainstorm

# Check logs
sudo journalctl -u postgresql -f
```

#### Backend Not Starting

```bash
# Check service status
sudo systemctl status brainstorm-backend

# Check logs
sudo journalctl -u brainstorm-backend -f

# Test manually
cd /opt/ForgeBrainStorm
cargo run --release
```

#### WebSocket Connection Issues

```bash
# Check nginx configuration
sudo nginx -t

# Check WebSocket endpoint
curl -i -N -H "Connection: Upgrade" -H "Upgrade: websocket" -H "Host: localhost" http://localhost:3000/ws

# Check CORS settings
curl -H "Origin: http://localhost:5173" -v http://localhost:3000/api/auth/me
```

#### High Memory Usage

```bash
# Check memory
free -h

# Check process
ps aux | grep brainstorm

# Restart if needed
sudo systemctl restart brainstorm-backend
```

#### Performance Issues

```bash
# Check CPU
top

# Check disk I/O
iotop

# Check database queries
psql -U brainstorm -d brainstorm -c "SELECT * FROM pg_stat_activity WHERE state = 'active';"

# Optimize database
psql -U brainstorm -d brainstorm -c "ANALYZE;"
```

### Debug Mode

Enable debug logging:

```bash
export RUST_LOG=debug
cargo run
```

### Database Migration Issues

```bash
# Check migration status
sqlx migrate info

# Reset database (WARNING: deletes all data)
sqlx database reset

# Run migrations again
sqlx migrate run
```

---

## Performance Tuning

### Database

```sql
-- Increase connection pool
ALTER SYSTEM SET max_connections = 200;

-- Increase shared buffers
ALTER SYSTEM SET shared_buffers = '2GB';

-- Increase work memory
ALTER SYSTEM SET work_mem = '64MB';

-- Restart PostgreSQL
sudo systemctl restart postgresql
```

### Backend

```bash
# Increase file descriptors
sudo sysctl -w fs.file-max=100000

# Increase TCP connections
sudo sysctl -w net.core.somaxconn=65535
sudo sysctl -w net.ipv4.tcp_max_syn_backlog=65535
```

### Nginx

```nginx
# In nginx.conf
worker_processes auto;
worker_connections 4096;

# In http block
keepalive_timeout 65;
keepalive_requests 100;
```

---

## Backup Strategy

### Automated Backups

Create `/opt/ForgeBrainStorm/scripts/backup.sh`:

```bash
#!/bin/bash

BACKUP_DIR="/opt/backups/forgebrainstorm"
DATE=$(date +%Y%m%d_%H%M%S)
RETENTION_DAYS=30

# Create backup directory
mkdir -p $BACKUP_DIR

# Backup database
pg_dump -U brainstorm -h localhost brainstorm | gzip > $BACKUP_DIR/db_$DATE.sql.gz

# Backup configuration
tar -czf $BACKUP_DIR/config_$DATE.tar.gz /opt/ForgeBrainStorm/config

# Backup logs
tar -czf $BACKUP_DIR/logs_$DATE.tar.gz /var/log/brainstorm

# Remove old backups
find $BACKUP_DIR -type f -mtime +$RETENTION_DAYS -delete

echo "Backup completed: $DATE"
```

```bash
# Make executable
chmod +x /opt/ForgeBrainStorm/scripts/backup.sh

# Add to crontab
crontab -e
```

```bash
# Backup daily at 2 AM
0 2 * * * /opt/ForgeBrainStorm/scripts/backup.sh
```

---

## Scaling

### Horizontal Scaling

For high traffic, deploy multiple backend instances:

```yaml
# docker-compose.prod.yml
services:
  backend-1:
    build: .
    environment:
      - INSTANCE_ID=1
  
  backend-2:
    build: .
    environment:
      - INSTANCE_ID=2
  
  nginx:
    image: nginx
    volumes:
      - ./nginx-lb.conf:/etc/nginx/nginx.conf
```

### Vertical Scaling

Increase server resources:
- More CPU cores
- More RAM
- Faster storage (SSD/NVMe)

### Database Scaling

- Read replicas for read-heavy workloads
- Connection pooling (PgBouncer)
- Query optimization
- Index optimization

---

## Support

### Documentation

- [API Documentation](./API.md)
- [Architecture](./ARCHITECTURE.md)
- [Security](./SECURITY.md)

### Community

- GitHub Issues: https://github.com/ForgeLabHub/ForgeBrainStorm/issues
- GitHub Discussions: https://github.com/ForgeLabHub/ForgeBrainStorm/discussions

### Professional Support

For enterprise support, contact: support@forgebrainstorm.com

---

*Last updated: 2026-01-28*
