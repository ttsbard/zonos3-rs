# Руководство zonos3-rs

[English guide](../en/guide.md) · [README](../../README.md)

## Что это

zonos3-rs — нативная Rust-библиотека для модели
[ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini) (через ggml) для синтеза
речи внутри процесса на Windows x64 CPU. Без сервера, сети, Python и
FFmpeg во время работы. Синтез многоязычный; язык по умолчанию в
`SynthRequest::new` и в примере `speak` — русский (`ru`), см.
[Выбор языка](#выбор-языка).

Cargo workspace из двух крейтов: `zonos3-sys` (узкий C ABI над C++ пайплайном)
и `zonos3` (безопасный API, WAV I/O, тесты, пример `speak`).

**Статус: прототип.** Синтез фразы целиком и голос по WAV/PCM-референсу
(speaker embedding) работают; что ещё не подключено — в
[ограничениях](#ограничения).

## Требования

- Windows x64 и CPU с AVX2 (ggml на MSVC собирается под `/arch:AVX2`);
- Rust через [rustup](https://rustup.rs/), тулчейн
  `stable-x86_64-pc-windows-msvc`;
- CMake ≥ 3.24 и Visual Studio Build Tools с VC++ toolset;
- MSVC runtime ([Visual C++ Redistributable x64](https://aka.ms/vc14/vc_redist.x64.exe));
- PowerShell 7;
- git в PATH.

## Модели

Скачайте три GGUF-файла из
[Zyphra/ZONOS3-Mini → gguf](https://huggingface.co/Zyphra/ZONOS3-Mini/tree/8843977b1f3340c2bd8d7082692809ad5189e33c/gguf)
и положите в одну папку:

| Файл | Назначение |
| --- | --- |
| `backbone-ptq.gguf` | основная модель синтеза |
| `zac-keep2.gguf` | ZAC-декодер аудио |
| `spk-encoder.gguf` | энкодер голоса по референсу |

## vendor-дерево и патчи

Сборка использует закреплённое ядро ZONOS3-Mini из `vendor/ZONOS3-Mini` с
патчами 0002–0004. Мелкий клон (`git clone --depth 1`) не содержит произвольный
старый SHA, поэтому ядро получают через fetch по SHA. Из корня репозитория:

```powershell
git init vendor/ZONOS3-Mini
git -C vendor/ZONOS3-Mini remote add origin https://github.com/Zyphra/ZONOS3-Mini
git -C vendor/ZONOS3-Mini fetch --depth 1 origin 9d9dfaae33f8b8303f22966e7b047fb976f261b2
git -C vendor/ZONOS3-Mini checkout --detach FETCH_HEAD
git -C vendor/ZONOS3-Mini submodule update --init --depth 1 servers/ggml/ggml third_party/zyphra-textnorm
git -C vendor/ZONOS3-Mini apply ..\..\patches\0002-retake-an-ending-left-unread.patch
git -C vendor/ZONOS3-Mini apply ..\..\patches\0003-textnorm-staticlib-artifact-path.patch
git -C vendor/ZONOS3-Mini apply ..\..\patches\0004-engine-options.patch
```

Порядок патчей важен: 0004 наложен на контекст, созданный 0002.

Патч `0001-read-a-ready-wav-without-ffmpeg` **не применяется**: WAV читает слой
Rust (`zonos3::read_wav`), FFmpeg не нужен вовсе.

Что делают патчи:

- `0002-retake-an-ending-left-unread`: LACI переснимает дубль, если чтение
  оборвалось до последнего токена текста; порог пересъёмки — переменная
  `ZONOS3_LACI_UNREAD_TOKENS`; в запись LACI добавлен `read_frame` — момент,
  когда текст был дочитан.
- `0003-textnorm-staticlib-artifact-path`: на MSVC cargo кладёт статический
  артефакт textnorm напрямую как `release/zyphra_textnorm.lib` — ровно то
  место, которое ждёт CMake; шаг копирования остаётся только для не-MSVC.
  Вторая часть — `CARGO_PROFILE_RELEASE_LTO=off` вместо `RUSTFLAGS -C lto=no`:
  `lto=fat` профиля оставляет собранные cargo зависимости в виде
  LLVM-bitcode, который MSVC link.exe разрешить не может (LNK2019).
- `0004-engine-options`: опции движка per-engine вместо переменных процесса:
  `warmup` (прогрев графов бэкбона и ZAC-линеек) и `laci_unread_tokens`
  (порог пересъёмки 0002). Соседние engine в одном процессе больше не влияют
  друг на друга.

ggml собирается статическим и без OpenMP: обвязка
`crates/zonos3-sys/native/CMakeLists.txt` форсит `BUILD_SHARED_LIBS=OFF`,
`GGML_BACKEND_DL=OFF`, `GGML_OPENMP=OFF` — в рантайме не нужны ни `ggml*.dll`,
ни OpenMP-библиотека.

## Сборка

Все cargo-команды идут через обёртку `.\scripts\cargo.ps1` — голый cargo на
Windows здесь не работает. Обёртка строит санитизированное окружение MSVC x64
(case-дубли переменных вроде `HTTP_PROXY`/`http_proxy` роняют MSBuild с
MSB6001, обрывки `GIT_CONFIG_*` ломают git), разрешает тулчейн
`stable-x86_64-pc-windows-msvc` через rustup и запускает cargo с этим
окружением.

```powershell
.\scripts\cargo.ps1 build --workspace
```

build.rs крейта `zonos3-sys` вызывает CMake, который собирает ggml/zonos3 и
Rust textnorm; первая сборка долгая.

Окружение сборки (редко нужно): `ZONOS3_UPSTREAM` — путь к `servers/ggml`
(по умолчанию `vendor/ZONOS3-Mini/servers/ggml`); `ZONOS3_CMAKE_GENERATOR`,
`ZONOS3_CMAKE_TOOLSET` — переопределить детект генератора и toolset.

## Переменные окружения

Три обязательных — из корня репозитория в PowerShell:

```powershell
$env:ZONOS3_MODELS_DIR = 'C:\models\zonos3-mini'
$env:ZONOS3_LACI_RU    = (Resolve-Path 'vendor/ZONOS3-Mini/assets/laci_heads/zonos3_mini_heads_ru.json').Path
$env:ZONOS3_REF_WAV    = 'C:\audio\my-voice.wav'
```

- `ZONOS3_MODELS_DIR` — папка с тремя GGUF-файлами из раздела
  [Модели](#модели).
- `ZONOS3_LACI_RU` — русские LACI-головы; нужен абсолютный путь,
  `Resolve-Path` разворачивает файл из vendor-дерева.
- `ZONOS3_REF_WAV` — референс голоса, на использование которого у вас есть
  право: RIFF/WAVE, PCM16 или float32, mono или stereo (сводится в mono),
  44100 или 16000 Гц, без ресемплинга.

Необязательные:

- `ZONOS3_OUT_DIR` — куда тесты пишут WAV (по умолчанию `target/smoke`).
- `SPK_THREADS` — потоки энкодера голоса; по умолчанию не больше 4 на CPU,
  переменная, выставленная до загрузки engine, переопределяет это значение.
- `ZAC_THREADS` — число потоков ZAC на CPU (по умолчанию — все аппаратные).
- `ZONOS3_NO_WARMUP` — отключить прогрев графа при загрузке.
- `ZONOS3_LACI_UNREAD_TOKENS` — порог пересъёмки LACI-дубля (патч 0002);
  снимается один раз при загрузке engine, выставленная до загрузки выигрывает.

Библиотека только читает переменные окружения и никогда их не пишет.

## Быстрая проверка

```powershell
.\scripts\cargo.ps1 run -p zonos3 --release --example speak '--' 'На горе стоял старый замок.' out.wav
```

Про `'--'`: PowerShell при вызове скрипта съедает первый голый `--`; обёртка
автоматически возвращает его для `test`, но для `run` пишите `'--'` в
кавычках. Второй аргумент (путь к WAV) необязателен — без него файл пишется
как `speak.wav`. Пример использует seed 42 и temperature 0.65, голос — из
`ZONOS3_REF_WAV`.

## Выбор языка

Язык по умолчанию — русский (`ru`): в `SynthRequest::new` и в примере
`speak`. В `SynthRequest::language` можно передать любой из 44 кодов
[реестра языков](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/model/src/zonos3/registries/languages.json)
закреплённого ядра; `en_us` и `en_gb` — два кода одного языка (английского).
Генерация PCM проверена: ru и de с LACI, en_us без LACI; качество и
остальные языки не проверялись.

```rust
let request = zonos3::SynthRequest::new("Hello, world!").language("en_us").laci(false);
```

LACI включён по умолчанию и требует соответствующую пару (язык, JSON) в
`EngineConfig.laci_heads`. Переменная `ZONOS3_LACI_RU` (см.
[переменные окружения](#переменные-окружения)) относится к русскому примеру
`speak` и тестам. Для языка без голов отключите LACI (`.laci(false)`).

## Тесты

Юнит-тесты без модели:

```powershell
.\scripts\cargo.ps1 test --workspace
```

Тесты с моделью — те же переменные окружения; WAV результатов пишутся в
`ZONOS3_OUT_DIR` (по умолчанию `target/smoke`). Запускайте цели по одной:

```powershell
.\scripts\cargo.ps1 test -p zonos3 --release --test smoke -- --ignored --nocapture
.\scripts\cargo.ps1 test -p zonos3 --release --test negative -- --ignored --nocapture --test-threads=1
.\scripts\cargo.ps1 test -p zonos3 --release --test lifecycle -- --ignored --nocapture
```

- `smoke`: «На горе стоял старый замок, а на двери висел замок.», seed 42,
  temperature 0.65, LACI включён; проверяет формат, энергию, NaN, запись
  LACI, сохраняет WAV.
- `negative`: отсутствующий файл, несовместимая модель (ZAC как бэкбон и
  наоборот), битый WAV, NaN/частота PCM, синтез без голоса, плохой язык.
- `lifecycle`: два последовательных синтеза, закрытие и повторная загрузка;
  замеры времени загрузки, времени до PCM, RTF, пикового working set и
  private bytes.

## Раскладка

```
crates/zonos3-sys     build.rs + native/ (C ABI: zonos3_capi.{h,cpp})
crates/zonos3         безопасный API, WAV I/O, тесты, пример speak
vendor/ZONOS3-Mini    закреплённое ядро 9d9dfaa + сабмодули ggml, textnorm
patches/              патчи, применённые к vendor
scripts/              cargo.ps1 + _env.ps1 — обёртка cargo
```

## API-контракт

Для встраивания в приложения.

**Потоки.** `zonos3::Engine` — `Send`, но осознанно `!Sync`: вызовы ABI
сериализуются внутренним мьютексом, но безопасный слой читает
`zonos3_last_error` после освобождения нативного мьютекса, поэтому два потока
с общим `&Engine` могли бы гоняться за текстом последней ошибки. Держите
engine в одном потоке: перемещайте по значению или охраняйте
`std::sync::Mutex<Engine>`. `Drop` допустим из любого потока —
`zonos3_engine_free` сначала присоединяет поток планировщика и ZAC-линейки и
лишь затем освобождает модели. Оба свойства закреплены доктестами
(`assert_send` и `compile_fail` на `Sync`).

**Прогрев.** `EngineConfig::default()` включает `warmup: true`: при загрузке
прогреваются граф бэкбона и ZAC-линейки, чтобы первый запрос не тащил
JIT-компиляцию. `ZONOS3_NO_WARMUP` в среде выключает прогрев независимо от
опции.

**Владельцы PCM.** На ABI `zonos3_pcm` владеет `samples` и `laci_record`;
освобождать только через `zonos3_pcm_free`, engine не хранит указатели внутрь.
Безопасный слой копирует данные в свои владеющие `Vec<f32>` /
`Option<String>` и сразу вызывает `zonos3_pcm_free`, так что `zonos3::Pcm` —
обычные владеющие данные без времён жизни.

**Отмена.** Её нет ни на ABI, ни в безопасном API. `synthesize` блокирует
вызывающий поток до финального аудио. Освобождение engine не отменяет идущий
синтез и не сериализуется с ним: `zonos3_engine_free` не берёт мьютекс
engine, поэтому вызывающая сторона C ABI обязана дождаться завершения всех
вызовов до освобождения — одновременные free и synthesize запрещены.

**Типы ошибок.** `zonos3::Error` — перечисление с `Display` и
`std::error::Error`; текст — последнее сообщение engine:

- `Arg` — плохой аргумент на безопасном слое или самом ABI;
- `State` — не тот порядок вызовов (синтез без голоса и т.п.);
- `Model` — модель не загрузилась или несовместима;
- `Audio` — плохое аудио голоса (пусто, NaN, частота);
- `Request` — запрос отклонён (текст, язык, маркеры);
- `Generation` — планировщик сообщил о неудаче;
- `Internal` — паника Rust или неизвестный нативный сбой у границы;
- `Io` — не удалось прочитать или записать файл (включая запись WAV);
  `Wav` — не тот формат WAV.

**Входы.** Текст непустой и без NUL-байтов (иначе `Arg`); язык — тег вроде
`"ru"` (по умолчанию `"ru"`); опционально seed (`None` — случайный),
temperature (`None` — дефолт реестра, 0.0 — жадно) и max_frames; LACI включён
по умолчанию (нужны головы для языка), нормализация текста тоже. Конфиг
engine: пути backbone и zac обязательны (пустые отклоняются с `Arg`),
spk-encoder опционален (включает голос из аудио), laci_heads — пары
(язык, путь к JSON); `batch_slots`/`max_frames`/`zac_threads` ≤ 0 — нативные
дефолты. Голос: `set_speaker_pcm` — mono f32, 44100 или 16000 Гц, непустой и
конечный (`Audio` при нарушении); `set_speaker_wav` — те же ограничения, что
у `ZONOS3_REF_WAV` (всё прочее — `Wav`). До первого синтеза голос нужно
выставить, иначе `State`.

## Ограничения

- Только Windows x64 CPU (дефолт `use_gpu = false`). Один синтез за раз на
  engine (внутренний мьютекс); для параллельных запросов — несколько engine.
- Потоковый PCM, отмена синтеза, стресс-тесты и упаковка ещё не сделаны;
  запущенный синтез нельзя прервать.
- Голос по WAV/PCM-референсу (speaker embedding через spk-encoder) работает;
  не подключены отдельные reference codes (zac-encoder + ssl-teacher),
  CFG-твин, акценты, редактирование речи. Steering (steer.gguf) в `v0.2.0` — экспериментальный, в руководстве не описан: [steering.md](steering.md).
- Защита у границы не абсолютна: паники Rust и исключения C++ переводятся в
  коды ошибок / `Error::Internal`, но `GGML_ABORT` внутри ggml (нарушение
  инвариантов) и `std::terminate` убивают весь процесс. Живучесть против
  таких сбоев — только отдельный процесс на синтез.

## См. также

- [English guide](../en/guide.md) · [README](../../README.md)
- [ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini) — модель;
  [GGUF-файлы](https://huggingface.co/Zyphra/ZONOS3-Mini/tree/8843977b1f3340c2bd8d7082692809ad5189e33c/gguf)
- [TTSBard](https://github.com/ttsbard/TTSBard) — приложение, для которого
  развивается библиотека
- Лицензия: [MIT](../../LICENSE) ·
  [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md)
