# zonos3-rs roadmap

**[English](#english) | [На русском](#русский)**

---

## English

**v0.1.0 provides no steering.** The library renders a phrase as-is, and the
README lists steering among the features that are not connected yet.

The next stage targets **v0.2.0 — expressive speech**, control over how a
phrase is delivered. The plan is preliminary. It promises no date and no
frozen API, so names and signatures may still change.

Under the hood steering is a set of vectors in an optional `steer.gguf` file.
The ggml core applies these vectors itself during generation, to the speaker
embedding or to internal states. No extra neural network and no postprocessing
are involved — the same forward pass produces the result. The pinned core's
[guide](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/docs/guide.md#steering-controls)
lists the available controls.

Steps, roughly in order.

- Load `steer.gguf` optionally, report load errors clearly and check the file
  for compatibility with the pinned core.
- List the available directions through the C ABI and a safe Rust API, and set
  controls for a phrase.
- Support `control_spans` for the hidden directions that allow them (Unicode,
  normalization, LACI reading).
- Compare neutral delivery with `delivery.whisper`, `delivery.loud`,
  `delivery.tempo` and `emotions.happy` on Russian phrases with a fixed voice
  and seed. Check by ear, measure RTF and memory, verify PCM correctness and
  rerun without the file to confirm no regression.
- Tune the value ranges for Russian.

Out of scope. Text markup and presets become a separate TTSBard task once the
checks above pass. Shouting remains experimental, and no sound tags are
promised.

---

## Русский

**В v0.1.0 steering не входит.** Библиотека озвучивает фразу как есть, а
README перечисляет steering среди ещё не подключённых возможностей.

Следующий этап нацелен на **v0.2.0 — выразительная речь**, то есть на
управление тем, как фраза звучит. План предварительный. Он не обещает ни
даты, ни зафиксированного API, поэтому имена и сигнатуры ещё могут измениться.

Внутри steering — набор векторов в необязательном файле `steer.gguf`. Ядро
ggml само применяет эти векторы при генерации, к speaker embedding или к
внутренним состояниям. Дополнительной нейросети и постобработки нет —
результат даёт тот же проход модели. Доступные управления перечислены в
[руководстве](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/docs/guide.md#steering-controls)
закреплённого ядра.

Шаги, примерно по порядку.

- Опционально загружать `steer.gguf`, понятно сообщать об ошибках загрузки и
  проверять файл на совместимость с закреплённым ядром.
- Отдавать через C ABI и безопасный Rust API список доступных направлений и
  позволять задать controls на фразу.
- Поддерживать `control_spans` для hidden-направлений, которые их допускают
  (Unicode, нормализация, чтение LACI).
- Сравнить на русских фразах с фиксированными голосом и seed нейтральную
  подачу с `delivery.whisper`, `delivery.loud`, `delivery.tempo` и
  `emotions.happy`. Проверить на слух, замерить RTF и память, убедиться в
  корректности PCM, а также повторить прогон без файла — поведение не должно
  измениться.
- Подобрать диапазоны значений для русского.

Вне рамок этапа. Текстовая разметка и пресеты станут отдельной задачей
TTSBard после того, как проверки выше пройдут. Крик остаётся экспериментом.
Звуковые теги не обещаем.
