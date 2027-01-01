# Steering research

[Русский](#русский) · [API and design](../en/steering.md) · [Measurements and reproduction](../../experiments/steering/README.md)

## What works

The `research/steering` branch adds experimental controls to the native bridge and Rust API. Release `v0.1.0` does not include them. The engine reads optional vectors from `steer.gguf` and scales each by a requested strength during synthesis. This needs no second synthesis model.

- `Engine::steer_directions` lists all 65 directions in the tested bundle. The 39 hidden directions can target text spans. The 26 raw directions adjust the speaker embedding for the whole phrase.
- `SynthRequest::control` targets a phrase. Use `span` with Unicode code point offsets for a passage. The engine rejects raw directions inside spans.
- The Russian pilot covered **4 of 65 directions (6.2%)** with one reference voice. We measured whisper, loudness, tempo and happiness across 71 renders. Neutral audio matched byte for byte with the bundle absent, loaded but unused, or set to zero in the tested cases.

## Next experiments

1. Score the 27 prepared blind pairs, first as rendered and then loudness-matched. Record effect recognition, intelligibility and voice identity. A louder take can be mistaken for a happier one. Audio and reports stay local.
2. Repeat across voices, texts and seeds. Compare `Reading` with `Rate` against annotated word boundaries, including numbers and emoji. Samples changed up to 0.6 seconds before a target. Whether listeners notice is open.
3. Test a raw direction on a full phrase. Measure individual emotions alongside valence and arousal before mixing controls. Publish presets and consider TTSBard markup only for effects listeners consistently recognize without losing words or speaker identity.

## Русский

[API и устройство](../ru/steering.md) · [Замеры и повторение эксперимента](../../experiments/steering/README.md)

### Что сделано

В ветке `research/steering` управление речью подключено через нативный интерфейс и Rust API. В релизе `v0.1.0` этой функции нет. Ядро читает векторы из необязательного файла `steer.gguf` и применяет их с заданной силой во время синтеза. Вторая модель синтеза для этого не нужна.

- `Engine::steer_directions` возвращает все 65 направлений проверенного набора. 39 направлений типа hidden меняют внутреннее состояние модели и применимы к фрагментам текста. Остальные 26 типа raw меняют представление голоса на всю фразу.
- `SynthRequest::control` задаёт эффект для фразы. Через `span` можно выделить фрагмент по позициям кодовых точек Unicode. Для raw такое применение отклоняется.
- На русском проверили **4 из 65 направлений (6,2%)** на одном голосе. В 71 варианте синтеза исследовали шёпот, громкость, темп и радостную интонацию. В проверенных примерах нейтральное аудио совпало побайтно без набора векторов, с загруженным набором без управления и при нулевой силе эффекта.

### Куда двигаться дальше

1. Оценить 27 подготовленных пар вслепую, сначала в исходном виде, затем с выровненной громкостью. Отдельно отметить узнаваемость эффекта, разборчивость и сохранность голоса. Более громкую речь легко принять за более радостную. Записи и отчёты остаются локально.
2. Повторить проверку на разных голосах, текстах и значениях seed. Сравнить `Reading` и `Rate` с размеченными границами слов, включая примеры с числами и эмодзи. Изменения сигнала начинались за 0,6 секунды до цели в отдельных случаях. Предстоит выяснить, слышно ли это.
3. Проверить raw на целой фразе. До смешивания эффектов сравнить отдельные эмоции с направлениями валентности и возбуждения. Для пресетов и разметки TTSBard отбирать эффекты, которые слушатели стабильно узнают без потери слов и узнаваемости голоса.
