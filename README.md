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
synthesizes Russian speech in-process on Windows x64 CPU — no server, network,
Python or FFmpeg at runtime.

**Status: prototype.** Whole-phrase synthesis works, and so does a voice from
a WAV/PCM reference (speaker embedding). Not connected yet: streaming output,
cancellation, separate reference codes via zac-encoder + ssl-teacher, steering
and speech editing.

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
синтезирующая русскую речь внутри процесса на Windows x64 CPU — без сервера,
сети, Python и FFmpeg во время работы.

**Статус: прототип.** Синтез фразы целиком работает, как и голос по
WAV/PCM-референсу (speaker embedding). Ещё не подключены: потоковый вывод,
отмена, отдельные reference codes через zac-encoder + ssl-teacher, steering и
редактирование речи.

- Только Windows x64 CPU (нужен AVX2); один синтез за раз на движок, идущий
  синтез отменить нельзя.

Установка и команды: [English guide](docs/en/guide.md) ·
[Руководство на русском](docs/ru/guide.md)

Лицензия: [MIT](LICENSE) · [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)

Создаётся для [TTSBard](https://github.com/ttsbard/TTSBard) · на основе
[Zyphra/ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini)
