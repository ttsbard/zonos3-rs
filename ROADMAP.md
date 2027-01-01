# zonos3-rs roadmap

**[English](#english) | [На русском](#русский)**

---

## English

**v0.1.0 provides no steering.** The library renders a phrase as-is, and the
README lists steering among the features that are not connected yet.

The next stage targets **v0.2.0 — expressive speech**, control over how a
phrase is delivered. The plan is preliminary. It promises no date and no
frozen API, so names and signatures may still change. Research notes and
the prototype plan: [docs/en/steering.md](docs/en/steering.md).

Under the hood steering is a set of vectors in an optional `steer.gguf` file.
The ggml core applies these vectors itself during generation, to the speaker
embedding or to internal states. No extra neural network and no postprocessing
are involved — the same forward pass produces the result. The pinned core's
[guide](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/docs/guide.md#steering-controls)
lists the available controls.

Steps, roughly in order.

- Load `steer.gguf` optionally, report load errors clearly and check the file
  for compatibility with the pinned core. **Done in the prototype:** a
  separately versioned `zonos3_engine_load_steer`; a missing or incompatible
  file fails the load with the reason.
- List the available directions through the C ABI and a safe Rust API, and set
  controls for a phrase. **Done in the prototype:** `Engine::steer_directions`,
  `SynthRequest::control`.
- Support `control_spans` for the hidden directions that allow them (Unicode,
  normalization, LACI reading). **In the prototype:** spans, a measured
  `span_rate` and the reading follow for `ru`. Two findings stay open: the
  default character rate places spans before their words, and the codec's
  delayed residual codebooks let a span reach up to 9 frames (0.6 s) of
  earlier audio.
- Compare neutral delivery with `delivery.whisper`, `delivery.loud`,
  `delivery.tempo` and `emotions.happy` on Russian phrases with a fixed voice
  and seed. Check by ear, measure RTF and memory, verify PCM correctness and
  rerun without the file to confirm no regression. **Measured:** neutral is
  bit-exact with and without the file and byte-identical to the v0.1.0 WAVs;
  RTF and memory are unchanged within noise; the bundle costs about 20 MiB.
  **Open:** the ear check — blind pairs are rendered, nobody has listened yet.
- Tune the value ranges for Russian. **Started:** the trial dose 0.5 stays
  within the seed-to-seed spread of neutral takes for all four controls; the
  bundle's own calibration (whisper ×2, loud ×2, happy ×4) is the starting
  point, measured at three seeds per dose. The ranges are decided after
  listening.

Measurements and the harness: [experiments/steering/README.md](experiments/steering/README.md).
See [research/steering progress and next steps](docs/development/README.md).

Out of scope. Text markup and presets become a separate TTSBard task once the
checks above pass. Shouting remains experimental, and no sound tags are
promised.

---

## Русский

**В v0.1.0 steering не входит.** Библиотека озвучивает фразу как есть, а
README перечисляет steering среди ещё не подключённых возможностей.

Следующий этап нацелен на **v0.2.0 — выразительная речь**, то есть на
управление тем, как фраза звучит. План предварительный. Он не обещает ни
даты, ни зафиксированного API, поэтому имена и сигнатуры ещё могут
измениться. Исследование и план прототипа: [docs/ru/steering.md](docs/ru/steering.md).

Внутри steering — набор векторов в необязательном файле `steer.gguf`. Ядро
ggml само применяет эти векторы при генерации, к speaker embedding или к
внутренним состояниям. Дополнительной нейросети и постобработки нет —
результат даёт тот же проход модели. Доступные управления перечислены в
[руководстве](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/docs/guide.md#steering-controls)
закреплённого ядра.

Шаги, примерно по порядку.

- Опционально загружать `steer.gguf`, понятно сообщать об ошибках загрузки и
  проверять файл на совместимость с закреплённым ядром. **Сделано в
  прототипе:** отдельная версионированная `zonos3_engine_load_steer`;
  отсутствующий или несовместимый файл заваливает загрузку с причиной.
- Отдавать через C ABI и безопасный Rust API список доступных направлений и
  позволять задать controls на фразу. **Сделано в прототипе:**
  `Engine::steer_directions`, `SynthRequest::control`.
- Поддерживать `control_spans` для hidden-направлений, которые их допускают
  (Unicode, нормализация, чтение LACI). **В прототипе:** спаны, измеренный
  `span_rate` и следование чтению для `ru`. Два вывода остаются открытыми:
  символьная скорость по умолчанию кладёт спаны раньше своих слов, а
  сдвинутые остаточные кодовые книги кодека дают спану задеть до 9 кадров
  (0.6 с) более раннего звука.
- Сравнить на русских фразах с фиксированными голосом и seed нейтральную
  подачу с `delivery.whisper`, `delivery.loud`, `delivery.tempo` и
  `emotions.happy`. Проверить на слух, замерить RTF и память, убедиться в
  корректности PCM, а также повторить прогон без файла — поведение не должно
  измениться. **Замерено:** нейтраль совпадает бит-в-бит с файлом и без него и
  побайтно с WAV v0.1.0; RTF и память не изменились в пределах шума; бандл
  стоит около 20 МиБ. **Открыто:** проверка на слух — слепые пары
  сгенерированы, слушать ещё никто не слушал.
- Подобрать диапазоны значений для русского. **Начато:** пробная доза 0.5
  остаётся внутри разброса нейтрали по seed для всех четырёх управлений;
  отправная точка — калибровка самого бандла (whisper ×2, loud ×2, happy ×4),
  измеренная по три seed на дозу. Диапазоны решаются после прослушивания.

Замеры и harness: [experiments/steering/README.md](experiments/steering/README.md).
См. [результаты и план исследований в research/steering](docs/development/README.md#русский).

Вне рамок этапа. Текстовая разметка и пресеты станут отдельной задачей
TTSBard после того, как проверки выше пройдут. Крик остаётся экспериментом.
Звуковые теги не обещаем.
