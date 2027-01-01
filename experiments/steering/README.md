# Steering vector checks / Проверка управляющих векторов

Measured checks of steering on zonos3-rs: first the preparation of the control vectors for the [cases.json](cases.json) fixtures (before any generation), then the Rust prototype of `research/steering` with real synthesis in Russian. The numbers characterize the rendered audio; they are not a substitute for listening.

Измеренные проверки steering в zonos3-rs: сначала подготовка управляющих векторов для фикстур [cases.json](cases.json) (до какой-либо генерации), затем прототип Rust из `research/steering` с реальным синтезом на русском. Числа характеризуют отрендеренный звук; они не заменяют прослушивание.

Related / См. также: [docs/en/steering.md](../../docs/en/steering.md), [docs/ru/steering.md](../../docs/ru/steering.md).

## Environment / Окружение

EN: Core `9d9dfaae33f8b8303f22966e7b047fb976f261b2` (the main repository's vendor tree, read-only through `ZONOS3_UPSTREAM`), MSVC, CPU AMD Ryzen 7 5700X, 64 GiB, Windows 11. Worktree `zonos3-rs-steering`, branch `research/steering`, 2027-01-01. Models `ZONOS3_MODELS_DIR`: `backbone-ptq.gguf` (SHA256 `66fceb6d…ceec`), `zac-keep2.gguf`, `spk-encoder.gguf`, `steer.gguf` (SHA256 `6e8e3f86e89a09801ce083b9286f43263ec696acfaff72e25aca537aa9efa90c`, bundle `studio_mect60k_x10`, 65 directions: 39 hidden on source 19/15, 26 raw). Voice `ZONOS3_REF_WAV`, LACI heads `zonos3_mini_heads_ru.json`, language `ru`, seed 42, temperature 0.65, LACI and normalization on.

RU: Ядро `9d9dfaae33f8b8303f22966e7b047fb976f261b2` (vendor-дерево основного репозитория, только чтение через `ZONOS3_UPSTREAM`), MSVC, CPU AMD Ryzen 7 5700X, 64 ГиБ, Windows 11. Worktree `zonos3-rs-steering`, ветка `research/steering`, 01.01.2027. Модели `ZONOS3_MODELS_DIR`: `backbone-ptq.gguf` (SHA256 `66fceb6d…ceec`), `zac-keep2.gguf`, `spk-encoder.gguf`, `steer.gguf` (SHA256 `6e8e3f86…fa90c`, бандл `studio_mect60k_x10`, 65 направлений: 39 hidden на source 19/15, 26 raw). Голос `ZONOS3_REF_WAV`, головы LACI `zonos3_mini_heads_ru.json`, язык `ru`, seed 42, temperature 0.65, LACI и нормализация включены.

## Procedure / Методика

EN: **Native checks (before generation).** For all nine cases of cases.json: source text length in Unicode scalar values and target substrings (zero-based, end-exclusive), then `zonos3_steer_resolve` with `frames_per_char=0` and `speaker_embedding=nullptr`. All nine accepted (table in the archive section below).

**Prototype run.** Two engines in turn in one process: **A** without the bundle, **B** with it. Stages: A renders the two neutral fixtures and the two v0.1.0 smoke phrases; B inventories the directions, renders all nine fixtures, the span probes and their neutral twins, the error matrix, the noise band (the neutral phrase at seeds 1–5) and the dose ladders (three takes per dose); a neutral take follows every steered stage. Every rendering is hashed (FNV-1a over the sample bits) and measured: duration, characters per second, peak and active-frame RMS (dBFS over 20 ms frames above −50 dBFS), clipped samples, zero-crossing rate, the energy ratio of the first difference (HF ratio, rises with high-frequency content), the share of frames with a periodicity peak at 70–400 Hz (voicing). The first bit-level and the first audible (>1e-3) difference from the neutral take of the same text are recorded for every steered rendering.

RU: **Нативные проверки (до генерации).** Для всех девяти кейсов cases.json: длина исходного текста в скалярных значениях Unicode и подстроки-цели (от нуля, конец не включается), затем `zonos3_steer_resolve` при `frames_per_char=0` и `speaker_embedding=nullptr`. Все девять приняты (таблица в архивном разделе ниже).

**Прогон прототипа.** Два движка по очереди в одном процессе: **A** без бандла, **B** с бандлом. Стадии: A рендерит две нейтральные фикстуры и две фразы smoke-теста v0.1.0; B снимает инвентаризацию направлений, рендерит все девять фикстур, спаны и их нейтральных двойников, матрицу ошибок, шумовую полосу (нейтральная фраза на seed 1–5) и лесенки доз (по три take на дозу); после каждой управляемой стадии — нейтральный take. Каждый рендер хешируется (FNV-1a по битам отсчётов) и измеряется: длительность, символов в секунду, пик и RMS активных кадров (dBFS по кадрам 20 мс выше −50 dBFS), клиппинг, частота переходов через ноль, отношение энергии первой разности (HF ratio, растёт с высокочастотной составляющей), доля кадров с пиком периодичности на 70–400 Гц (voicing). Для каждого управляемого рендера записаны первое битовое и первое слышимое (>1e-3) расхождение с нейтралью того же текста.

## Results / Результаты

### 1. Neutral regression / Регрессия нейтрали — bit-exact / бит-в-бит

| Rendering / Рендер | Hash / Хеш | Samples / Отсчётов |
|---|---|---|
| a/neutral-start, a/neutral-repeat (no bundle / без бандла) | `ca6860dd4d04d006` | 132 300 |
| b/neutral-start, b/neutral-repeat, b/zero-dose (4 controls × 0.0) | `ca6860dd4d04d006` | 132 300 |
| b/neutral-after-steered, b/neutral-after-matrix, c/neutral-after-ladders | `ca6860dd4d04d006` | 132 300 |
| b/span-rate-zero-dose-word == b/neutral-whisper-word | `a294e34ee119e541` | 120 540 |
| a/castle-ru-seed42.wav == `target/smoke/castle-ru-seed42.wav` of v0.1.0 | byte-identical / побайтно | 352 844 bytes |
| a/metro-ru-seed42.wav == `target/smoke/metro-ru-seed42.wav` of v0.1.0 | byte-identical / побайтно | 370 484 bytes |

EN: The bundle, zero doses, steered calls before a neutral one and rejected requests change nothing: the same PCM to the bit, and the new build reproduces the v0.1.0 WAVs of the main repository byte for byte (H1, H4 of the research notes). After the fast-forward into `main` (`a907aac`) the build, the unit tests and `steering_invariants` passed in the main repository on its own `vendor/`, and the neutral WAVs the test saved are byte-identical to the final run's `a/neutral-start.wav`, `b/neutral-start.wav` and `b/neutral-whisper-word.wav`.

RU: Бандл, нулевые дозы, управляемые вызовы перед нейтральным и отклонённые запросы ничего не меняют: тот же PCM до бита, а новая сборка воспроизводит WAV v0.1.0 основного репозитория байт в байт (Г1, Г4 заметок исследования). После fast-forward в `main` (`a907aac`) сборка, юнит-тесты и `steering_invariants` прошли в основном репозитории на его собственном `vendor/`, а сохранённые тестом нейтральные WAV побайтно совпали с `a/neutral-start.wav`, `b/neutral-start.wav` и `b/neutral-whisper-word.wav` финального прогона.

### 2. Error matrix / Матрица ошибок

| Case / Случай | Status | Message / Сообщение |
|---|---|---|
| controls on an engine without the bundle / controls без бандла | Request | This server has no steering bundle (place steer.gguf next to the backbone or pass --steer); `controls` are unavailable. |
| unknown id / неизвестный id | Request | Unknown control 'delivery.nosuch'; see /v2/controls. |
| raw on a span / raw в спане | Request | Control 'identity.gender' moves the speaker embedding and cannot vary inside a request; only hidden-space controls take spans. |
| overlap `[9,15)` and `[6,10)` / пересечение | Request | control spans [6, 10) and [9, ...) overlap. |
| outside the text `[0,1000)` / вне текста | Request | control span [0, 1000) is outside the text (0..26). |
| empty span `[10,6)` / пустой спан | Request | control span [10, 6) is outside the text (0..26). |
| NaN dose / неконечная доза | Request | Control 'delivery.loud' must be finite. |
| NUL byte in an id / NUL в id | Arg | control id contains a NUL byte |
| NaN or negative `span_rate` / NaN или отрицательный `span_rate` | Arg | span_rate must be finite and >= 0 (0 = the core's default) |
| spans out of text order / спаны в обратном порядке | accepted, sorted / принято, отсортировано | — |

EN: Every rejection comes before generation; the neutral take after them equals the baseline to the bit.

RU: Каждый отказ происходит до генерации; нейтральный take после них равен базе до бита.

### 3. Whole phrase at dose 0.5 against the neutral spread / Вся фраза при дозе 0.5 против разброса нейтрали

| Take / Take | audio, s | RMS dBFS | voiced | HF ratio | ZCR/s |
|---|---:|---:|---:|---:|---:|
| neutral, seed 42 / нейтраль, seed 42 | 3.00 | −32.7 | 0.85 | 0.011 | 2567 |
| neutral, 6 seeds / нейтраль, 6 seed | 2.67–3.33 | −32.7…−23.6 | 0.82–0.89 | 0.005–0.011 | 1903–3099 |
| delivery.whisper 0.5 | 2.80 | −22.5 | 0.86 | 0.005 | 2202 |
| delivery.loud 0.5 | 3.07 | −25.6 | 0.87 | 0.005 | 1936 |
| delivery.tempo 0.5 | 2.73 | −24.7 | 0.82 | 0.009 | 3192 |
| emotions.happy 0.5 | 3.13 | −23.4 | 0.77 | 0.006 | 3166 |

EN: Each control at 0.5 changes the audio (different hashes, the first difference at sample 0) and keeps the PCM finite and unclipped, but every proxy stays inside the band neutral takes show across seeds. Seed 42 is the quietest of the six neutral takes, so the "+8…+10 dB" of the steered takes against it is not an effect.

RU: Каждое управление при 0.5 меняет звук (другие хеши, первое расхождение в отсчёте 0) и сохраняет PCM конечным и без клиппинга, но все прокси остаются внутри полосы, которую нейтральные take показывают от seed к seed. Seed 42 — самый тихой из шести нейтральных take, поэтому «+8…+10 dB» управляемых take относительно него — не эффект.

### 4. Spans / Спаны

| Span (delivery.whisper 0.5 unless noted) | Follow | first bit diff, s | first audible, s | Bound, s | Reading / Чтение |
|---|---|---:|---:|---:|---|
| «тихо» `[6,10)` | rate 1.0 | 0.000 | 0.137 | 0.00 | residual codebooks cover the clip start / остаточные книги накрывают начало |
| «секрет» `[16,22)`, line with a number and an emoji / фраза с числом и эмодзи | rate 1.0 | 0.374 | 0.399 | 0.27 | 57 frames bit-identical with reading; the word is read at 3.84 s, rate puts it at 0.87 s / с reading 57 кадров бит-в-бит; слово читается на 3.84 с, rate кладёт его на 0.87 с |
| «секрет» `[16,22)` | reading | 3.842 | 3.856 | — | at the word / у слова |
| «повтори» `[18,25)` | rate 1.0 | 0.574 | 0.664 | 0.40 | the word is spoken at ~2 s / слово звучит около 2 с |
| «повтори» `[18,25)` | rate 1.58 (measured / измеренный) | 1.317 | 1.390 | 1.00 | moves to the word / сдвигается к слову |
| «тихо» `[6,10)` | reading | 0.117 | 0.139 | — | — |
| two spans out of order: loud 2 «громко» `[32,38)`, whisper 2 «тихо» `[18,22)` / два спана в обратном порядке | rate | 0.440 | 0.456 | 0.20 | accepted, sorted / принято, отсортировано |
| the same / те же | reading | 0.440 | 0.456 | — | — |
| happy 1.5 «радостно» `[34,42)`, loud 2 «громко» `[25,31)` (docs illustration / иллюстрация docs) | reading | 1.374 | 1.396 | — | at «громко» / у «громко» |

EN: A span at dose 0 renders bit-identical to neutral, so the span path itself perturbs nothing. The first difference moves with the span's position and never precedes its ramp by more than 9 frames (0.6 s): the codec's stream is sheared, and the step that generates a frame's semantic codebook also emits the residual codebooks of the 9 frames before it (`zonos3_slot_sample`). The semantic codebook is scoped by the ramp exactly. The default character rate (1.0 frame per code point) is 1.6–2.7× too fast for this voice: spans land before their words; a rate measured on an earlier take (audio frames / code points) moves them to the words, and `reading` follows the actual reading — the only reliable placement around numbers, where the positions of the source text no longer match the normalized text being read.

RU: Спан с нулевой дозой рендерится бит-в-бит как нейтраль — сам путь спанов ничего не возмущает. Первое расхождение двигается вместе с позицией спана и не бывает раньше рампы более чем на 9 кадров (0.6 с): поток кодека сдвинут, и шаг, генерирующий семантическую книгу кадра, выдаёт и остаточные книги 9 кадров до него (`zonos3_slot_sample`). Семантическая книга ограничена рампой ровно. Символьная скорость по умолчанию (1.0 кадр на кодовую позицию) для этого голоса в 1.6–2.7 раза слишком быстрая: спаны ложатся раньше своих слов; скорость, измеренная по более раннему take (кадры звука / кодовые позиции), сдвигает их к словам, а `reading` ведёт по факту чтения — единственная надёжная привязка вокруг чисел, где позиции исходного текста уже не совпадают с читаемым нормализованным.

### 5. Dose ladders, three takes per dose / Лесенки доз, по три take на дозу

| Control × dose | RMS dBFS min / mean / max | duration × neutral | voiced | HF ratio | Outside the neutral band / Вне полосы нейтрали |
|---|---|---:|---:|---:|---|
| neutral band / полоса нейтрали (6 seeds) | −32.7 … −23.6 (mean −28.2) | 0.89–1.11 | 0.82–0.89 | 0.005–0.011 | — |
| delivery.whisper × 1 | −29.3 / −25.4 / −22.7 | 0.96 | 0.83 | 0.014 | nothing / ничего |
| delivery.whisper × 2 | −27.3 / −25.7 / −24.5 | 1.23 (0.93–1.67) | 0.76 | 0.020 | HF: all high / все выше |
| delivery.whisper × 3 | −31.9 / −26.4 / −22.1 | 1.16 | 0.78 | 0.040 | HF: all high (4× neutral) / все выше (4× нейтрали) |
| delivery.loud × 1 | −26.5 / −22.8 / −20.1 | 0.94 | 0.80 | 0.008 | nothing / ничего |
| delivery.loud × 2 | −24.0 / −21.8 / −18.2 | 0.99 | 0.83 | 0.009 | nothing; mean +6.4 dB / ничего; в среднем +6.4 dB |
| delivery.loud × 4 | −27.6 / −21.0 / −16.8 | 0.91 | 0.78 | 0.012 | voiced: all low / все ниже |
| delivery.tempo × −2 | −27.5 / −25.8 / −23.4 | 1.38 (1.33–1.47) | 0.89 | 0.008 | duration: all high / все выше |
| delivery.tempo × −1 | −28.7 / −25.7 / −23.4 | 1.11 | 0.84 | 0.008 | nothing; mean at the band's top / ничего; среднее на верхней границе |
| delivery.tempo × 1 | −30.0 / −23.8 / −19.3 | 0.89 | 0.82 | 0.008 | nothing / ничего |
| delivery.tempo × 2 | −28.7 / −27.0 / −26.0 | 0.91 | 0.82 | 0.007 | nothing / ничего |
| emotions.happy × 2 | −24.3 / −22.5 / −19.2 | 1.01 | 0.82 | 0.009 | nothing / ничего |
| emotions.happy × 4 | −22.1 / −18.6 / −13.9 | 1.01 | 0.80 | 0.015 | RMS: all high (+9.6 dB) / все выше (+9.6 dB) |
| emotions.happy × 6 | −18.1 / −15.7 / −13.3 | 1.05 | 0.78 | 0.015 | RMS high, voiced low, HF high / RMS выше, voiced ниже, HF выше |

EN: All 39 ladder takes are finite, non-silent and unclipped. "All high / all low": every one of the three takes left the six-seed neutral band in that direction.

RU: Все 39 take лесенок конечны, не тихие и без клиппинга. «Все выше / все ниже»: каждый из трёх take вышел за полосу нейтрали (шесть seed) в эту сторону.

### 6. Performance and memory / Производительность и память

| | without the bundle / без бандла | with the bundle / с бандлом |
|---|---:|---:|
| engine load (warm file cache) / загрузка движка | 1.0 s | 0.9–1.1 s |
| working set after load / рабочий набор после загрузки | 1.42 GiB | 1.44 GiB |
| private bytes after load / private после загрузки | 2.20 GiB | 2.22 GiB |
| RTF, neutral takes / нейтральные take | 0.47 | 0.43 |
| RTF, ladders (steered) / лесенки (управляемые) | — | 0.43 |

EN: Final run: 71 renderings, 224.9 s of audio in 97.1 s (RTF 0.43), 58 checks, 0 failures; peak working set 1.69 GiB, private 2.65 GiB with two engines loaded in turn in one process. The bundle costs about 20 MiB and no measurable time; steering stays within the run-to-run spread of RTF (0.43–0.49 over the final runs; one earlier run at 0.55–0.60 while the machine was also compiling).

RU: Финальный прогон: 71 рендер, 224.9 с звука за 97.1 с (RTF 0.43), 58 проверок, 0 отказов; пик рабочего набора 1.69 GiB, private 2.65 GiB при двух движках, загруженных по очереди в одном процессе. Бандл стоит около 20 МиБ и не даёт измеримых затрат времени; steering остаётся в пределах разброса RTF между прогонами (0.43–0.49 в финальных прогонах; один ранний — 0.55–0.60, пока машина ещё компилировала).

## Interpretation / Интерпретация

EN: The neutral path is intact to the bit, with and without the bundle, and the new build reproduces v0.1.0. Steering itself costs nothing measurable. The four trial controls act on this voice, each along its own proxy: whisper raises the HF ratio monotonically (×2 is the first dose where all takes leave the band, ×3 reaches four times neutral) and lowers voicing; loud raises RMS by about the +7 dB the bundle's calibration promises at ×2; tempo stretches the duration at −2 and shortens it slightly at +1…+2, with roughly half the effect of the bundle's timing table; happy shows as loudness and arousal from ×4. At 0.5 all four metrics stayed within the observed neutral range. Starting points for Russian, pending listening: whisper 2–3, loud 2, tempo −2…+2 (the effect grows slowly), happy 4. Spans are scoped to their words with two caveats: the default character rate has to be replaced by a measured one or by `reading`, and up to 0.6 s of audio before a span changes in its residual detail.

RU: Нейтральный путь цел до бита, с бандлом и без, а новая сборка воспроизводит v0.1.0. Сам steering не стоит ничего измеримого. Четыре пробных управления действуют на этот голос, каждое по своему прокси: whisper монотонно поднимает HF ratio (×2 — первая доза, где все take выходят из полосы, ×3 даёт четыре нейтрали) и снижает voiced; loud поднимает RMS примерно на +7 dB, как обещает калибровка бандла для ×2; tempo растягивает длительность на −2 и слегка сокращает на +1…+2, с эффектом примерно вдвое меньше таблицы бандла; happy проявляется как громкость и возбуждение с ×4. При 0.5 все четыре метрики остались в пределах разброса нейтрального синтеза. Отправные точки для русского, до прослушивания: whisper 2–3, loud 2, tempo −2…+2 (эффект растёт медленно), happy 4. Спаны ограничены своими словами с двумя оговорками: символьную скорость по умолчанию нужно заменить измеренной или `reading`, и до 0.6 с звука до спана меняются в остаточных деталях.

## Blind listening / Слепое прослушивание

EN: 27 pairs «neutral — steered» on one voice and seed with the sides shuffled by a fixed seed, `listening/NN-A.wav` / `NN-B.wav`; the key is in `listening/key.json`. Mark, per pair, where the take is louder / faster / a whisper / more cheerful, or "no difference"; the criterion is recognition above chance with intelligibility kept.

RU: 27 пар «нейтраль — управление» на одном голосе и seed, стороны перемешаны фиксированным seed, `listening/NN-A.wav` / `NN-B.wav`; ключ — в `listening/key.json`. Отмечайте для каждой пары, где take громче / быстрее / шёпот / радостнее, либо «нет разницы»; критерий — узнавание лучше случайного при сохранении разборчивости.

## Reproduce / Воспроизвести

```
# in the main repository / в основном репозитории (own vendor/, no ZONOS3_UPSTREAM / свой vendor/, ZONOS3_UPSTREAM не нужен)
.\scripts\cargo.ps1 run -p zonos3 --release --example steer
.\scripts\cargo.ps1 test -p zonos3 --release --test steering -- --ignored --nocapture
```

EN: Env: `ZONOS3_MODELS_DIR`, `ZONOS3_STEER_GGUF`, `ZONOS3_LACI_RU`, `ZONOS3_REF_WAV`; optional `ZONOS3_OUT_DIR` (default `.work/ai/steering/out`: `a/` baseline, `b/` fixtures and spans, `n/` the noise band, `c/` ladders, `listening/`, `report.json`) and `ZONOS3_REFERENCE_DIR` (the v0.1.0 smoke WAVs). The harness exits 1 when a check fails. Local logs: `.work/ai/steering/logs/`.

RU: Переменные: `ZONOS3_MODELS_DIR`, `ZONOS3_STEER_GGUF`, `ZONOS3_LACI_RU`, `ZONOS3_REF_WAV`; опционально `ZONOS3_OUT_DIR` (по умолчанию `.work/ai/steering/out`: `a/` база, `b/` фикстуры и спаны, `n/` шумовая полоса, `c/` лесенки, `listening/`, `report.json`) и `ZONOS3_REFERENCE_DIR` (WAV smoke-теста v0.1.0). Harness выходит с кодом 1, если проверка не прошла. Локальные журналы: `.work/ai/steering/logs/`.

## Archive: vector preparation before generation / Архив: подготовка векторов до генерации

EN: Temporary local C++ harness, MSVC, CPU, on the build of commit `c9ab765`. For all nine cases of cases.json the source text length in Unicode scalar values and the target substrings were checked, then controls, spans and text length were passed to `zonos3_steer_resolve` with `frames_per_char=0` and `speaker_embedding=nullptr`. All nine were accepted. The norms are the L2 norm of the resulting hidden vector at dose 0.5; they say nothing about the strength of the audible effect.

RU: Временный локальный C++ тест, MSVC, CPU, на сборке коммита `c9ab765`. Для всех девяти кейсов cases.json проверены длина исходного текста в скалярных значениях Unicode и подстроки-цели, затем в `zonos3_steer_resolve` переданы controls, спаны и длина текста при `frames_per_char=0`, `speaker_embedding=nullptr`. Все девять приняты. Нормы — норма L2 полученного hidden-вектора при дозе 0.5; они ничего не говорят о силе слышимого эффекта.

| Case / Кейс | Controls, dose 0.5 / Controls, доза 0.5 | L2 norm / Норма L2 | Result / Результат |
|---|---|---|---|
| neutral-start | none / нет | 0 | accepted / принято |
| zero-dose | 4 controls × 0.0 | 0 | accepted / принято |
| trial-delivery-whisper | delivery.whisper 0.5, whole text / весь текст | 0.0202545 | accepted / принято |
| trial-delivery-loud | delivery.loud 0.5, whole text / весь текст | 0.00864019 | accepted / принято |
| trial-delivery-tempo | delivery.tempo 0.5, whole text / весь текст | 0.0139383 | accepted / принято |
| trial-emotions-happy | emotions.happy 0.5, whole text / весь текст | 0.00955274 | accepted / принято |
| neutral-repeat | none / нет | 0 | accepted / принято |
| span-reading-whisper-word | span «тихо» [6,10), delivery.whisper 0.5 | 0.0202545 | accepted / принято |
| span-reading-whisper-secret | span «секрет» [16,22), delivery.whisper 0.5 | 0.0202545 | accepted / принято |
| extra probe: identity.age / доп. проба | span [6,10), length / длина 26 | — | rejected as raw (expected) / отклонено как raw (ожидаемо) |
| extra probe: two spans / два спана | length / длина 26: delivery.loud [11,15), then / затем delivery.whisper [6,10), both 0.5 | — | accepted, sorted / принято, отсортировано |
| extra probe: intersection / пересечение | length / длина 26: [9,15) and / и [6,10) | — | rejected as intersection / отклонено как пересечение |
