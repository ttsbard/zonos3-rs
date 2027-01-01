# zonos3-rs

Native Rust bindings for ZONOS3-Mini (ggml): in-process text-to-speech on a
Windows x64 CPU.
Нативная обёртка ZONOS3-Mini (ggml) на Rust: синтез речи внутри процесса на
Windows x64 CPU.

**[English](#english) | [На русском](#русский)**

---

## English

zonos3-rs is a native Rust library for
[ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini) (built through ggml) that
synthesizes speech in-process on Windows x64 CPU — no server, network,
Python or FFmpeg at runtime. The synthesis is multilingual: the pinned core's
[language registry](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/model/src/zonos3/registries/languages.json)
holds 44 codes for 43 languages (`en_us` and `en_gb` are English variants),
and the default in `SynthRequest::new` and the `speak` example is Russian
(`ru`). PCM generation is verified for ru and de with LACI and for en_us
without LACI; quality and the other languages are not verified.

**Status: prototype.** Whole-phrase synthesis works, and so does a voice from
a WAV/PCM reference (speaker embedding). Missing in v0.1.0: streaming output,
cancellation, separate reference codes via zac-encoder + ssl-teacher, steering
and speech editing.

This branch adds experimental [steering controls](docs/development/README.md).

The next-stage plan lives in the [roadmap](ROADMAP.md#english).

- Windows x64 CPU only (AVX2 required); one synthesis at a time per engine,
  and a running synthesis cannot be cancelled.

Setup and commands: [English guide](docs/en/guide.md) ·
[Русское руководство](docs/ru/guide.md)

License: [MIT](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)

Built for [TTSBard](https://github.com/ttsbard/TTSBard) · based on
[Zyphra/ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini)

---

## Русский

zonos3-rs — нативная Rust-библиотека для
[ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini) (сборка через ggml),
синтезирующая речь внутри процесса на Windows x64 CPU — без сервера, сети,
Python и FFmpeg во время работы. Синтез многоязычный: в
[реестре языков](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/model/src/zonos3/registries/languages.json)
закреплённого ядра 44 кода для 43 языков (`en_us` и `en_gb` — варианты
английского), по умолчанию в `SynthRequest::new` и в примере `speak` —
русский (`ru`). Проверена генерация PCM: ru и de с LACI, en_us без LACI;
качество и остальные языки не проверялись.

**Статус: прототип.** Синтез фразы целиком работает, как и голос по
WAV/PCM-референсу (speaker embedding). В v0.1.0 отсутствуют: потоковый вывод,
отмена, отдельные reference codes через zac-encoder + ssl-teacher, steering и
редактирование речи.

В этой ветке доступно экспериментальное [управление речью](docs/development/README.md#русский).

План следующего этапа — в [дорожной карте](ROADMAP.md#русский).

- Только Windows x64 CPU (нужен AVX2); один синтез за раз на движок, идущий
  синтез отменить нельзя.

Установка и команды: [English guide](docs/en/guide.md) ·
[Руководство на русском](docs/ru/guide.md)

Лицензия: [MIT](LICENSE) · [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)

Создаётся для [TTSBard](https://github.com/ttsbard/TTSBard) · на основе
[Zyphra/ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini)
