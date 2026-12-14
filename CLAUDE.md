# nginx-rust — инструкции для Claude

Это форк nginx, в котором ядро nginx переносится на Rust. Вся работа по порту
идёт в каталоге `rust/` на ветке `feat/tokio-runtime` и в ветках от неё.
Ветка `master` повторяет upstream nginx: в ней ничего не меняем.

## Главные правила

1. **Оригинальные исходники на C (`src/`, `auto/`, `conf/`, `misc/`, `docs/`)
   не изменяются.** Порт живёт только в `rust/`. Эталонные программы
   (harness) могут извлекать или включать C-код из `src/`, но не правят его.
2. **Сначала совместимость, потом улучшения.** Rust-порт воспроизводит
   поведение C-оригинала, включая странности: обрезанную проверку месяца,
   день 0, знаковый `char` в `ngx_strcasestrn` и т. п. Подозрения на
   уязвимости и UB записываются в `rust/SECURITY_FINDINGS.md` (NRS-xxx).
   Исправления безопасности и поведения откладываются до завершения порта,
   если только проблема не мешает исследованию, тестированию или дальнейшей
   разработке. Любое неизбежное расхождение явно документируется.
3. **Никаких заявлений сверх доказанного.** «Differential tests pass» значит,
   что вывод Rust совпадает с C на зафиксированных фикстурах. Это не
   «полная эквивалентность», не «готово к продакшену» и не «аудит
   безопасности». Платформенные оговорки (Linux x86_64, glibc, 64-bit
   `time_t`, знаковый `char`) указываются явно.
4. **Без внешних зависимостей в `nginx-core`.** Пока это возможно, только
   `std`. Новая зависимость в любом крейте требует обоснования в PR.
5. **Коммит и push только после полной локальной проверки** (см. ниже).
   В `feat/tokio-runtime` сам не мёржить, только через PR и ревью владельца.

## Структура

```
rust/
  Cargo.toml                 workspace (edition 2024, resolver 3)
  rust-toolchain.toml        закреплён 1.85.1
  crates/nginx-core/         порт src/core/*.c
    src/ngx_<модуль>[_<группа>].rs
    tests/fixtures/*.tsv     эталонные векторы, сгенерированные из C
  crates/nginx-runtime/      заготовка рантайма на tokio (не порт event-слоя)
  reference/                 эталонные программы на C и скрипты генерации фикстур
  PORTING.md                 реестр порта: статус по модулям и группам функций
  *_PORT_AUDIT.md            аудиты покрытия функций по модулю
  *_INTEGRATION_AUDIT.md     аудиты интеграции и блокеры
  SECURITY_FINDINGS.md       журнал находок NRS-xxx
.github/workflows/rust-core.yml   CI: fmt, Clippy, тесты Debug и Release
```

## Порядок работы над модулем (porting gate)

Единица прогресса — один исходный файл `src/core/*.c`. Крупный файл
переносится группами функций.

1. **Анализ.** Перечислить функции, макросы, типы, зависимости, ширину
   платформенных типов и статические помощники. Для крупного модуля
   завести или обновить `rust/<MODULE>_PORT_AUDIT.md` с номерами строк
   C-определений.
2. **Эталон.** Написать harness `rust/reference/<модуль>[_<группа>].c`,
   который собирается против неизменённого C из закреплённой ревизии и
   печатает векторы в `crates/nginx-core/tests/fixtures/<имя>.tsv`.
   Генерация детерминированная: фиксированный seed, без времени и адресов.
   Граничные случаи включаются явно. Системные вызовы (close/unlink и т. п.)
   заменяются детерминированными заглушками, и это документируется.
   Harness и скрипт генерации **обязательно коммитятся** вместе с фикстурами.
   Верификатор `rust/reference/<фикстура>.c` пересчитывает каждое значение
   фикстуры через неизменённый C. Без него `verify.sh` и CI падают.
   Формат заголовков (`REF-FIXTURE`, `REF-SOURCES`, `REF-EXTRACT`,
   `REF-LDFLAGS`) описан в `rust/reference/README.md`.
3. **Порт.** Реализовать в `crates/nginx-core/src/ngx_<...>.rs` на безопасном
   Rust: смещения вместо указателей, проверяемый доступ к срезам,
   generation-bound handles вместо сырых адресов. `unsafe` только с
   комментарием `// SAFETY:` и обоснованием в PR. Совместимость с C ABI не
   заявляется, пока она не проверена.
4. **Тесты.** Дифференциальный тест читает `.tsv` и сравнивает результат
   побайтно. Исключение — то, что C-контракт не гарантирует: например,
   у `memcmp` сравнивается только знак. Плюс регрессионные тесты на
   инварианты Rust: владение, чужие handles, устаревшие handles.
5. **Проверка** (из каталога `rust/`):
   ```sh
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo test --workspace --locked
   cargo test --release -p nginx-core --locked
   reference/verify.sh              # C-верификаторы всех фикстур
   ```
   Плюс прогон верификаторов под санитайзерами:
   `ASAN_OPTIONS=allocator_may_return_null=1
   REF_CFLAGS="-fsanitize=address,undefined -fno-sanitize-recover=undefined"
   rust/reference/verify.sh`.
   Эталонный результат — CI на закреплённом 1.85.1. Если локально другой
   toolchain и Clippy сообщает новые lint'ы, которых нет в 1.85.1, их
   не «чинят» в рамках модуля, а упоминают в PR. И наоборот: на более новом
   Clippy часть lint'ов 1.85.1 стала необязательной, поэтому локально
   добавлять `-W clippy::format_collect` (именно на нём упал PR #11).
6. **Документация.** Обновить строку в `rust/PORTING.md`: модуль, Rust-файл,
   статус, коммит, объём доказательства (N векторов × что сравнивается,
   платформа) и счётчик `N/43`. Обновить аудит модуля. Новые подозрения
   записать в `SECURITY_FINDINGS.md`.
7. **Коммит и PR.** Ветка `feat/core-<модуль>` от `feat/tokio-runtime`.
   PR в `feat/tokio-runtime`. Сообщения коммитов в стиле Conventional
   Commits, как в истории:
   - `feat(core): port NGINX <что> to Rust`
   - `fix(core): ...`, `docs(core): ...`, `chore(core): ...`, `ci(rust): ...`

## Статусы в PORTING.md

- `Complete (differential)` — все функции C-файла перенесены и прошли
  дифференциальные тесты. Только тогда модуль входит в счётчик `N/43`.
- `Partial (...)` — перенесена часть групп функций или остались
  незакрытые ветки (OOM, ABI, интеграция).
- `Not started`.

## Текущее состояние (2026-12-13)

- Готово (differential): `ngx_crc32`, `ngx_murmurhash`, `ngx_parse`,
  `ngx_parse_time`, `ngx_palloc`, `ngx_array`, `ngx_list`, `ngx_queue`,
  `ngx_rbtree`, `ngx_string`. Итого 10/43.
- `ngx_hash.c`: Partial — готовы ключи и точный хеш (`ngx_hash_init`,
  `ngx_hash_find`); остались wildcard (`ngx_hash_wildcard_init`,
  `ngx_hash_find_wc_*`, `ngx_hash_find_combined`) и сборщик ключей
  (`ngx_hash_keys_array_init`, `ngx_hash_add_key`). См. `HASH_PORT_AUDIT.md`.
- `ngx_string.c`: Complete (differential). Строковое rbtree работает на
  `NgxRbtree`, `ngx_pstrdup_in` — на `NgxPool`. Вне объёма модуля (раздел
  «Resolution» в `STRING_MODULE_INTEGRATION_AUDIT.md`): C ABI и замена
  заголовка, подключение к runtime, платформы кроме Linux x86_64.
- `ngx_palloc.c`: Complete (differential), включая ветки отказа выделения
  (`NgxAllocFaultPlan`, фикстуры `palloc_faults` и `palloc_cleanup_faults`).
  Вне объёма модуля (раздел «Completion scope» в `PALLOC_PORT_AUDIT.md`):
  C ABI, реальные файловые операции, `NGX_DEBUG_PALLOC`, reset после
  регистрации cleanup (в дереве nginx не используется).
- Все 35 фикстур подтверждены верификаторами в `rust/reference/`
  (≈1,32 млн проверок, gcc и clang, чисто под ASan/UBSan). Для первых 25
  исходные генераторы не сохранились, поэтому байт-в-байт перегенерация
  невозможна, но каждое сохранённое значение пересчитывается из
  неизменённого C. Новые фикстуры делаются по образцу `palloc_faults.c`:
  одна программа и генерирует (`verify.sh --generate <имя>`), и проверяет.
- Upstream-workflows nginx `Check Version Bump`, `Check Commit Message(s)` и
  `F5 Contributor License Agreement (CLA)` отключены в настройках Actions
  форка (2026-12-13). Файлы оставлены как в upstream, чтобы не было
  конфликтов при синхронизации `master`. `pull_request_target` не разрешать.

## Следующие шаги

1. Остаток `ngx_hash` (wildcard, сборщик ключей), затем модули `src/core`
   без ОС-зависимостей: `ngx_md5`,
   `ngx_sha1`, `ngx_siphash`, `ngx_radix_tree`, `ngx_json*`, `ngx_inet`.
2. Позже: санитайзеры (ASan/UBSan) на C для находок NRS, cargo-fuzz,
   затем event-слой на tokio, сборка бинарника, `nginx-tests`,
   нагрузочное сравнение с оригиналом.
