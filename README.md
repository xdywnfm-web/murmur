# Murmur — Rust / Windows

> **⚠️ ОЧЕНЬ СЫРАЯ ВЕРСИЯ. НЕ ИСПОЛЬЗОВАТЬ.**
>
> Это ранний экспериментальный форк. Приложение очень нестабильно, многие функции
> работают непредсказуемо, возможны падения и потеря данных. Требуется множество
> доработок. Используйте оригинальный Murmur для macOS или ждите стабильного релиза.

**Версия 1.0.0.** Порт [Murmur](https://github.com/Orverl/murmur) на Rust для Windows. Оригинал — macOS-приложение на SwiftUI; здесь тот же принцип: локальная расшифровка, без облака и подписок.

## Что уже работает

- Локальная расшифровка аудио и видео через `whisper.cpp` (`whisper-cli.exe`), таймкоды слов для караоке-подсветки.
- Словарь имён и терминов: подсказка Whisper для редких имён и названий.
- Извлечение аудио 16 кГц mono через FFmpeg.
- Скачивание моделей Whisper с Hugging Face.
- Библиотека записей: JSON в `%APPDATA%\Murmur\library`, список, переименование, удаление.
- Плеер: play/pause и перемотка ±5 секунд; клик по реплике перематывает. Звук автоматически кэшируется в AAC, поэтому играет даже если исходник удалён.
- Живой прогресс: этапы подготовки, расшифровки, синхронизации, спикеров и сохранения с процентами.
- При выходе приложение аккуратно завершает запись и дочерние процессы (`ffmpeg`, `whisper-cli`, `yt-dlp`).
- Языки, автоопределение, перевод на английский, beam search.
- CLI, **Tauri 2 + Svelte** и резервный egui-GUI.
- Экспорт: TXT, TXT с таймкодами, SRT, WebVTT, Markdown, JSON, с именами спикеров.
- Ollama: сводка, главное, задачи, главы, моменты для Shorts, чат по записи. Приложение работает и без Ollama.
- yt-dlp: установка с проверкой SHA-256, скачивание видео MP4 или только звука по ссылке.
- Запись: микрофон + WASAPI loopback (весь системный звук) или второе устройство; дорожки смешиваются для плеера.
- Спикеры: pyannote-сегментация + Titanet (~45 МБ, скачивается в настройках) или две дорожки; без модели — ECAPA/тон. Количество спикеров: авто или 1–6, пересчёт без повторной расшифровки.
- Клипы 1080×1920: умный кроп с отслеживанием лица (Windows FaceDetector), 4 стиля субтитров, заголовок, волна для аудио.

## Ограничения

- Умный кроп ищет лица через Windows FaceDetector; если лиц нет (запись экрана), видео вписывается с размытым фоном.
- Диаризация рассчитана на двух спикеров. Для точных созвонов надёжнее писать микрофон и системный звук двумя дорожками.
- Нейромодель спикеров не входит в установщик: 84 МБ скачиваются один раз из настроек. Без неё работает определение по тону.
- Системный звук захватывается через WASAPI loopback с устройства воспроизведения по умолчанию; при смене устройства во время записи поток может прерваться.
- Для ИИ нужен установленный [Ollama](https://ollama.com); модель по умолчанию `qwen3:8b`.

## Сборка

Готовые файлы: `Murmur.exe` (портативный) и `Murmur-Setup.exe` (NSIS) в корне проекта. MSI — в `src-tauri\target\release\bundle\msi`.

Из исходников:

```powershell
npm install
npm run tauri:build
```

Нужен Rust (MSVC toolchain) и FFmpeg в `PATH` либо `ffmpeg.exe` рядом с бинарником / в `bin\`.

## Первый запуск

```powershell
cargo run -- tools install-whisper
cargo run -- models download small
cargo run -- transcribe "C:\video.mp4" --model small --lang ru --format srt
```

GUI:

```powershell
npm install
npm run tauri:dev
```

Сборка установщика:

```powershell
npm run tauri:build
```

Резервный egui-GUI (без Tauri):

```powershell
cargo run -- gui
```

Или просто `cargo run` без аргументов.

## Tauri UI

- `ui/` — Svelte 5 + Vite, дизайн-токены в `ui/src/app.css`.
- `src-tauri/` — команды Tauri и конфиг окна.
- `src/lib.rs` — ядро без UI-зависимостей.
- `src/main.rs` + `src/gui.rs` — CLI и резервный egui.

Дизайн перенесён из оригинала: акцент `#665EF5`, радиусы 8/12/16, отступы 4/8/12/16/24/32, палитра спикеров, тёмная/светлая темы. Шрифт — Inter (SF Pro нельзя распространять), иконки — Lucide вместо SF Symbols. Это близкое соответствие, а не буквальный пиксель-в-пиксель.

## Архитектура

```text
src/                 ядро (audio, whisper, ai, face, clips, recorder, loopback, downloader)
src-tauri/           Tauri 2 shell + команды
ui/                  Svelte + Vite интерфейс
```

Tauri-команды: `list_models`, `tools_status`, `install_whisper`, `download_model`, `transcribe`, `save_transcript`, `list_library`, `delete_transcript`, `rename_transcript`, `prepare_playback`, `ollama_models`, `analyze_transcript`, `chat_transcript`, `install_ytdlp`, `download_url`, `list_record_devices`, `start_recording`, `stop_recording`, `render_clip`, `install_speaker_model`.

## CLI

```text
murmur transcribe <input> [--model small] [--lang auto] [--format srt]
                          [--output path] [--translate] [--high-accuracy]
                          [--threads 6] [--diarize] [--speakers 0]
murmur models list
murmur models download <id>
murmur models path <id>
murmur tools install-whisper
murmur tools install-ytdlp
murmur tools check
murmur devices
murmur clip <input> [--start 0] [--end 5] [--title "Клип"] [--transcript file.json]
             [--subtitle-style karaoke|bold|neon|minimal] [--no-face-crop]
murmur faces <input>
murmur review <transcript.json> [--start 0] [--end 60] [--white "Аня"] [--black "Борис"]
              [--model gpt-oss:20b] [--base-url http://127.0.0.1:11434]
              [--output out.mp4] [--no-render] [--no-face-crop]
murmur loopback-test --seconds 1
murmur record-test "<device>" [--system] --seconds 1
murmur gui
```

Модели: `tiny`, `base`, `small`, `large-v3-turbo-q5`, `large-v3-turbo`, `large-v3`.

## Шахматный разбор

На странице «Клипы» есть секция «Шахматный разбор»: выберите диапазон 4–14 реплик, имена игроков и нажмите «Сгенерировать разбор». Ходы выбираются детерминированно из легальных вариантов, модель пишет только оценки/комментарии — поэтому партия всегда легальна. Используется готовая расшифровка и локальная Ollama; повторный Whisper не запускается. По умолчанию рекомендуется `ollama pull gpt-oss:20b`, модель выбирается в настройках. После генерации можно посмотреть ходы и собрать вертикальный MP4 1080×1920 с eval bar, оценками и комментариями.

CLI:

```text
murmur review transcript.json --start 0 --end 60 --white "Аня" --black "Борис" --model gpt-oss:20b
```

## Где лежат данные

`%APPDATA%\Murmur`

- `models` — модели Whisper.
- `tools\whisper` — `whisper-cli.exe` и DLL.
- `tools\yt-dlp` — `yt-dlp.exe`.
- `tools\diarization` — модель спикеров ECAPA-TDNN.
- `library` — JSON расшифровок.
- `media` — кэш звука для плеера (AAC/M4A).
- `recordings` — дорожки записей.
- `temp` — временные WAV и JSON.

Клипы сохраняются в `Видео\Murmur` (или `Загрузки\Murmur`), скачанные файлы — в `Загрузки\Murmur`.

## Зависимости

- [whisper.cpp](https://github.com/ggml-org/whisper.cpp) — Windows x64 build.
- [FFmpeg](https://ffmpeg.org) — извлечение аудио и рендер клипов.
- Модели [ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp) на Hugging Face.
- [ECAPA-TDNN speaker embeddings](https://huggingface.co/kenrunio/transcriber-speaker-onnx) (Apache-2.0, SpeechBrain) — диаризация, скачивается по требованию.
- Windows FaceDetector и WASAPI — системные API Windows 10/11, без отдельных пакетов.

## Лицензия

MIT. Оригинальный Murmur — MIT, copyright (c) 2026 Murmur contributors. См. `LICENSE`.
