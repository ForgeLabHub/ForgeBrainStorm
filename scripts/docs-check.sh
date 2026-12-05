#!/usr/bin/env bash
# Проверка документации: обязательные файлы, живые ссылки, полнота спецификаций модулей.
set -uo pipefail
failures=0
ok()  { printf '  \033[32mok\033[0m    %s\n' "$1"; }
bad() { printf '  \033[31mfail\033[0m  %s\n' "$1"; failures=$((failures+1)); }

printf '\nОбязательные документы\n'
required=(
  README.md BUILD.md
  docs/index.md
  docs/runtime.md docs/uno.md docs/game-modes.md
  docs/architecture/overview.md docs/architecture/system-context.md
  docs/database/storage.md
  docs/api/conventions.md
  docs/operations/deployment.md docs/operations/monitoring.md
  docs/security/secrets.md
  docs/verification/matrix.md
  docs/modules/module-template.md
)
for f in "${required[@]}"; do [ -s "$f" ] && ok "$f" || bad "$f отсутствует или пуст"; done

printf '\nСпецификации модулей\n'
shopt -s nullglob
headings=("Назначение" "Сценарии" "Контракт" "Данные" "Права" "Зависимости" "Конфигурация" "Сборка" "Тесты" "Наблюдаемость" "Ограничения")
module_ok=1
for m in docs/modules/*.md; do
  # карта модулей и шаблон — не спецификации: 11 разделов от них не требуется
  case "$m" in *module-template.md|*-map.md) continue ;; esac
  for h in "${headings[@]}"; do
    if ! grep -qi "$h" "$m"; then bad "$m: нет раздела «$h»"; module_ok=0; fi
  done
done
[ "$module_ok" -eq 1 ] && ok "все спецификации содержат 11 разделов"

printf '\nСсылки\n'
broken=0
while IFS= read -r line; do
  file="${line%%:*}"; target="$(printf '%s' "$line" | sed -n 's/.*](\([^)#]*\).*/\1/p')"
  [ -z "$target" ] && continue
  # frontend/public/docs — сгенерированное зеркало (scripts/sync_public_docs.py):
  # абсолютные пути в нём — это адреса сайта, а не файлы репозитория.
  case "$file" in ./frontend/public/docs/*) continue ;; esac
  case "$target" in http*|mailto:*|\#*|/*) continue ;; esac
  base="$(dirname "$file")"
  if [ ! -e "$base/$target" ] && [ ! -e "$target" ]; then bad "$file -> $target (битая ссылка)"; broken=$((broken+1)); fi
done < <(grep -rnoE '\[[^]]*\]\([^)]+\)' --include='*.md' \
  --exclude-dir=node_modules --exclude-dir=.venv --exclude-dir=venv \
  --exclude-dir=target --exclude-dir=.svelte-kit --exclude-dir=build \
  --exclude-dir=dist --exclude-dir=.git --exclude-dir=.toolchain \
  --exclude-dir=.openhands . 2>/dev/null)
[ "$broken" -eq 0 ] && ok "битых относительных ссылок нет"

printf '\nОтладочные артефакты\n'
stray="$(find . -type f \( -name '*.bak*' -o -name '*.fixbak' -o -name '*.orig' \) \
  -not -path './.git/*' -not -path './node_modules/*' -not -path '*/node_modules/*' \
  -not -path './target/*' -not -path './.venv/*' \
  -not -path './.toolchain/*' -not -path './.openhands/*' | head -5)"
[ -z "$stray" ] && ok "временных копий в репозитории нет" || { bad "в репозитории лежат копии: $stray"; }

printf '\n'
if [ "$failures" -gt 0 ]; then printf '\033[31m%d проблем в документации\033[0m\n' "$failures"; exit 1; fi
printf '\033[32mДокументация согласована\033[0m\n'
