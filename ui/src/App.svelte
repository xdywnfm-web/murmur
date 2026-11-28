<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { invoke, convertFileSrc } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { open, save, confirm as confirmDialog } from '@tauri-apps/plugin-dialog';
  import {
    Plus, Search, Settings, Mic, Film, Music, Star, Play, Pause, Download, Sparkles,
    Copy, ChevronDown, SkipBack, SkipForward, ListMusic, Sun, Moon, Check, X,
    Upload, FileAudio, RefreshCw, Globe, Users, Clock, HardDrive, Link, Circle,
    ChevronRight, Square, Trash2, Pencil, Swords
  } from '@lucide/svelte';
  import type { ModelInfo, Transcript, Progress, Analysis, ChessReview } from './lib/types';

  let filePath = '';
  let transcript: Transcript | null = null;
  let models: ModelInfo[] = [];
  let modelId = 'small';
  let lang = 'auto';
  let speakerCount = '2';
  let asrPrompt = '';
  let translate = false;
  let highAccuracy = false;
  let threads = 6;
  let busy = false;
  let progress = 0;
  let status = 'Выберите файл или перетащите его в окно';
  let activeTab: 'overview' | 'transcript' | 'clips' = 'overview';
  let transcriptView: 'segments' | 'speakers' | 'text' = 'segments';
  let theme: 'dark' | 'light' = 'dark';
  let showSettings = false;
  let exportFormat = 'srt';
  let searchQuery = '';
  let library: Transcript[] = [];
  let dragging = false;
  let whisperInstalled = false;
  let ffmpegPath = '';
  let unlisten: (() => void) | undefined;
  let unlistenDrop: (() => void) | undefined;
  let showRecognition = true;
  let audio: HTMLAudioElement | undefined;
  let playing = false;
  let currentTime = 0;
  let audioDuration = 0;
  let clockRaf = 0;
  let ollamaUrl = 'http://127.0.0.1:11434';
  let ollamaModel = 'qwen3:8b';
  let ollamaModels: string[] = [];
  let aiBusy = false;
  let chatQuestion = '';
  let chatAnswer = '';
  let ytdlpInstalled = false;
  let speakerModelInstalled = false;
  let speakerModelBusy = false;
  let preparingAudio = false;
  let audioRepairId = '';
  let diarizing = false;
  let showDownload = false;
  let downloadUrl = '';
  let downloadAudioOnly = true;
  let downloading = false;
  let downloadStatus = '';
  let showRecord = false;
  let recordDevices: string[] = [];
  let recordDevice = '';
  let systemDevice = '';
  let recordingPath = '';
  let recordingMic = '';
  let recordingSystem = '';
  let recording = false;
  let recordElapsed = 0;
  let recordTimer: ReturnType<typeof setInterval> | undefined;
  let clipStart = 0;
  let clipEnd = 30;
  let clipBusy = false;
  let clipStatus = '';
  let smartCrop = true;
  let clipStyle = 'karaoke';
  let reviewBusy = false;
  let reviewStatus = '';
  let reviewStart = 0;
  let reviewEnd = 60;
  let reviewWhite = '';
  let reviewBlack = '';
  let showOnboarding = false;
  let largeText = false;

  try {
    const saved = localStorage.getItem('murmur-settings');
    if (saved) {
      const prefs = JSON.parse(saved);
      modelId = prefs.modelId ?? modelId;
      lang = prefs.lang ?? lang;
      speakerCount = prefs.speakerCount ?? speakerCount;
      asrPrompt = prefs.asrPrompt ?? asrPrompt;
      threads = Number(prefs.threads) || threads;
      ollamaUrl = prefs.ollamaUrl ?? ollamaUrl;
      ollamaModel = prefs.ollamaModel ?? ollamaModel;
    }
  } catch {
    // Broken preferences fall back to defaults.
  }

  $: {
    try {
      localStorage.setItem(
        'murmur-settings',
        JSON.stringify({ modelId, lang, threads, ollamaUrl, ollamaModel, speakerCount, asrPrompt })
      );
    } catch {
      // Storage can be unavailable; settings still work for this session.
    }
  }

  const speakerPalette = ['#8C6BFF', '#26ADF2', '#FA8C33', '#33C78C', '#F25999', '#D9B826', '#598CFF', '#E64D4D'];
  const judgmentMeta: Record<string, { label: string; color: string }> = {
    brilliant: { label: 'Блестяще', color: '#1BACA6' },
    great: { label: 'Отлично', color: '#5C8BB0' },
    best: { label: 'Лучший ход', color: '#81B64C' },
    excellent: { label: 'Превосходно', color: '#A3C14A' },
    good: { label: 'Хорошо', color: '#95AF8A' },
    book: { label: 'По теории', color: '#A88865' },
    inaccuracy: { label: 'Неточность', color: '#F7C631' },
    mistake: { label: 'Ошибка', color: '#FFA459' },
    blunder: { label: 'Зевок', color: '#FA412D' },
    miss: { label: 'Упущение', color: '#FF7769' },
    mate: { label: 'Мат', color: '#F0C040' },
    resign: { label: 'Сдача', color: '#8A8A8A' }
  };
  const bars = Array.from({ length: 96 }, (_, i) => {
    const value = 20 + Math.abs(Math.sin(i * 0.63) + Math.sin(i * 0.17) * 0.45) * 70;
    return Math.min(100, Math.round(value));
  });

  $: selectedModel = models.find((m) => m.id === modelId);
  $: modelInstalled = selectedModel?.installed ?? false;
  $: segments = transcript?.segments ?? [];
  $: filteredSegments = segments.filter((s) => !searchQuery || s.text.toLowerCase().includes(searchQuery.toLowerCase()));
  $: currentTitle = transcript?.title ?? 'Новая запись';
  $: totalDuration = transcript?.duration ? formatTime(transcript.duration) : '—';
  $: languageLabel = transcript?.language ? languageName(transcript.language) : '—';
  $: wordCount = segments.reduce((sum, segment) => sum + segment.text.split(/\s+/).filter(Boolean).length, 0);
  $: speakerStats = (() => {
    const totals = new Map<number, number>();
    for (const segment of segments) {
      if (segment.speaker === undefined) continue;
      totals.set(segment.speaker, (totals.get(segment.speaker) ?? 0) + (segment.end - segment.start));
    }
    const total = [...totals.values()].reduce((sum, time) => sum + time, 0);
    return [...totals.entries()]
      .sort((left, right) => left[0] - right[0])
      .map(([speaker, time]) => ({
        speaker,
        time,
        percent: total > 0 ? (time / total) * 100 : 0
      }));
  })();
  $: speakerGroups = (() => {
    const groups = new Map<number, typeof segments>();
    for (const segment of segments) {
      if (segment.speaker === undefined) continue;
      const list = groups.get(segment.speaker) ?? [];
      list.push(segment);
      groups.set(segment.speaker, list);
    }
    return [...groups.entries()]
      .sort((left, right) => left[0] - right[0])
      .map(([speaker, list]) => ({
        speaker,
        segments: list,
        time: list.reduce((sum, segment) => sum + (segment.end - segment.start), 0)
      }));
  })();
  $: audioSrc = transcript?.playback_path || transcript?.source_path
    ? toAsset(transcript.playback_path || transcript.source_path!)
    : '';
  $: if (transcript?.source_path) {
    currentTime = 0;
    audioDuration = 0;
    playing = false;
    stopClock();
    audio?.pause();
  }

  onMount(async () => {
    const savedTheme = localStorage.getItem('murmur-theme');
    if (savedTheme === 'light' || savedTheme === 'dark') theme = savedTheme;
    applyTheme();

    try {
      models = await invoke<ModelInfo[]>('list_models');
      if (!models.find((m) => m.id === modelId)?.installed) {
        const installed = models.find((m) => m.installed);
        if (installed) modelId = installed.id;
      }
      const tools = await invoke<{ whisper: string | null; ffmpeg: string; ytdlp: string | null; speaker_model: boolean }>('tools_status');
      whisperInstalled = !!tools.whisper;
      ffmpegPath = tools.ffmpeg;
      ytdlpInstalled = !!tools.ytdlp;
      speakerModelInstalled = !!tools.speaker_model;
      library = await invoke<Transcript[]>('list_library');
      if (library.length > 0) {
        transcript = library[0];
        status = 'Запись загружена';
        reviewStart = 0;
        reviewEnd = Math.min(60, library[0].duration ?? 60);
        reviewStatus = '';
        void preparePlayback();
      }
    } catch (error) {
      status = `Не удалось загрузить настройки: ${error}`;
    }

    try {
      unlisten = await listen<Progress>('murmur-progress', (event) => {
        progress = event.payload.progress;
        status = event.payload.status;
        if (downloading) downloadStatus = event.payload.status;
        if (reviewBusy) reviewStatus = event.payload.status;
      });
    } catch {
      // Browser preview: no Tauri event bridge.
    }

    try {
      unlistenDrop = await getCurrentWebview().onDragDropEvent((event) => {
        const payload = event.payload as { type: string; paths?: string[] };
        if (payload.type === 'enter' || payload.type === 'over') dragging = true;
        if (payload.type === 'leave' || payload.type === 'drop') dragging = false;
        if (payload.type === 'drop' && payload.paths?.length) {
          filePath = payload.paths[0];
          transcript = null;
          progress = 0;
          status = 'Файл выбран';
          activeTab = 'overview';
        }
      });
    } catch {
      // Browser preview: native drag-drop is Tauri-only.
    }

    checkOllama(true);
    if (!localStorage.getItem('murmur-onboarded')) showOnboarding = true;
  });

  onDestroy(() => {
    unlisten?.();
    unlistenDrop?.();
    if (recordTimer) clearInterval(recordTimer);
    stopClock();
  });

  function applyTheme() {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem('murmur-theme', theme);
  }

  function toggleTheme() {
    theme = theme === 'dark' ? 'light' : 'dark';
    applyTheme();
  }

  async function pickFile() {
    try {
      const selected = await open({
        multiple: false,
        directory: false,
        filters: [
          {
            name: 'Аудио и видео',
            extensions: ['mp3', 'm4a', 'wav', 'flac', 'ogg', 'opus', 'aac', 'mp4', 'mov', 'mkv', 'webm', 'avi']
          }
        ]
      });
      if (typeof selected !== 'string') return;
      filePath = selected;
      transcript = null;
      recordingPath = '';
      recordingMic = '';
      recordingSystem = '';
      progress = 0;
      status = 'Файл выбран';
      activeTab = 'overview';
    } catch (error) {
      status = `Не удалось открыть файл: ${error}`;
    }
  }

  async function transcribe() {
    if (!filePath || busy) return;
    busy = true;
    progress = 0;
    status = 'Подготовка...';
    try {
      const result = await invoke<Transcript>('transcribe', {
        input: filePath,
        model: modelId,
        lang,
        translate,
        highAccuracy: highAccuracy,
        threads,
        speakerCount: speakerCount === 'auto' ? 0 : Number(speakerCount),
        prompt: asrPrompt,
        mic: recordingPath && recordingPath === filePath ? recordingMic : null,
        system: recordingPath && recordingPath === filePath ? recordingSystem : null
      });
      transcript = result;
      library = await invoke<Transcript[]>('list_library');
      activeTab = 'transcript';
      progress = 1;
      status = 'Готово';
      audioRepairId = '';
      reviewStart = 0;
      reviewEnd = Math.min(60, result.duration ?? 60);
      reviewStatus = '';
      void preparePlayback();
    } catch (error) {
      status = `Ошибка: ${error}`;
    } finally {
      busy = false;
    }
  }

  async function downloadModel() {
    if (busy) return;
    busy = true;
    progress = 0;
    status = `Скачивание ${selectedModel?.name ?? 'модели'}...`;
    try {
      await invoke<string>('download_model', { id: modelId });
      models = await invoke<ModelInfo[]>('list_models');
      status = 'Модель установлена';
    } catch (error) {
      status = `Ошибка: ${error}`;
    } finally {
      busy = false;
    }
  }

  async function installWhisper() {
    if (busy) return;
    busy = true;
    progress = 0;
    status = 'Установка whisper.cpp...';
    try {
      await invoke<string>('install_whisper');
      whisperInstalled = true;
      status = 'whisper.cpp установлен';
    } catch (error) {
      status = `Ошибка: ${error}`;
    } finally {
      busy = false;
    }
  }

  async function exportTranscript() {
    if (!transcript) return;
    const extension = exportFormat === 'txt-timed' ? 'txt' : exportFormat;
    const defaultName = `${safeName(transcript.title)}.${extension}`;
    try {
      const path = await save({ defaultPath: defaultName });
      if (typeof path !== 'string') return;
      await invoke('save_transcript', { transcript, format: exportFormat, path });
      status = `Сохранено: ${path}`;
    } catch (error) {
      status = `Ошибка сохранения: ${error}`;
    }
  }

  async function copyTranscript() {
    if (!transcript) return;
    await navigator.clipboard.writeText(segments.map((segment) => segment.text).join('\n'));
    status = 'Текст скопирован';
  }

  function toAsset(path: string): string {
    try {
      return convertFileSrc(path);
    } catch {
      return path;
    }
  }

  function startClock() {
    if (clockRaf) cancelAnimationFrame(clockRaf);
    const tick = () => {
      if (!audio || audio.paused) return;
      currentTime = audio.currentTime;
      clockRaf = requestAnimationFrame(tick);
    };
    tick();
  }

  function stopClock() {
    if (clockRaf) cancelAnimationFrame(clockRaf);
    clockRaf = 0;
  }

  function togglePlay() {
    if (!audio || !audioSrc) return;
    if (audio.paused) {
      audio
        .play()
        .then(() => {
          playing = true;
          startClock();
          if (status === 'Не удалось открыть аудиофайл') status = 'Воспроизведение';
        })
        .catch((error) => {
          status = `Не удалось воспроизвести: ${error}`;
        });
    } else {
      audio.pause();
      playing = false;
      stopClock();
    }
  }

  function seekBy(seconds: number) {
    if (!audio) return;
    const max = Number.isFinite(audio.duration) ? audio.duration : 0;
    audio.currentTime = Math.max(0, Math.min(max, audio.currentTime + seconds));
  }

  function seekTo(seconds: number) {
    if (!audio) return;
    audio.currentTime = seconds;
    currentTime = seconds;
    void audio
      .play()
      .then(() => {
        playing = true;
        startClock();
      })
      .catch(() => {});
  }

  function jumpTo(seconds: number) {
    activeTab = 'transcript';
    seekTo(seconds);
  }

  function onTimeUpdate() {
    if (audio) currentTime = audio.currentTime;
  }

  function onLoadedMetadata() {
    if (audio) audioDuration = Number.isFinite(audio.duration) ? audio.duration : 0;
    if (status === 'Не удалось открыть аудиофайл') status = 'Запись загружена';
  }

  async function preparePlayback(force = false) {
    const current = transcript;
    if (!current || preparingAudio) return;
    if (!force && current.playback_path) return;
    preparingAudio = true;
    status = 'Подготовка звука для плеера...';
    try {
      const path = await invoke<string>('prepare_playback', { transcript: current });
      if (transcript?.id === current.id) {
        transcript = { ...current, playback_path: path };
      }
      library = library.map((item) =>
        item.id === current.id ? { ...item, playback_path: path } : item
      );
      audio?.load();
      if (status === 'Подготовка звука для плеера...') status = 'Запись загружена';
    } catch (error) {
      status = `Не удалось подготовить звук: ${error}`;
    } finally {
      preparingAudio = false;
    }
  }

  function onAudioError() {
    if (!audioSrc || !audio?.error) return;
    if (audio.error.code === MediaError.MEDIA_ERR_ABORTED) return;
    playing = false;
    stopClock();
    if (transcript && !preparingAudio && audioRepairId !== transcript.id) {
      audioRepairId = transcript.id;
      void preparePlayback(true);
    } else {
      status = 'Не удалось открыть аудиофайл';
    }
  }

  function startNew() {
    transcript = null;
    filePath = '';
    recordingPath = '';
    recordingMic = '';
    recordingSystem = '';
    chatQuestion = '';
    chatAnswer = '';
    activeTab = 'overview';
    transcriptView = 'segments';
    playing = false;
    audioRepairId = '';
    reviewStatus = '';
    stopClock();
    status = 'Выберите файл или перетащите его в окно';
  }

  async function checkOllama(silent = false) {
    try {
      ollamaModels = await invoke<string[]>('ollama_models', { baseUrl: ollamaUrl });
      if (!silent) status = `Ollama: доступно моделей ${ollamaModels.length}`;
    } catch (error) {
      ollamaModels = [];
      if (!silent) status = `Ollama: ${error}`;
    }
  }

  function ollamaReadyText(): string {
    if (ollamaModels.length === 0) return 'Ollama не подключён';
    const found = ollamaModels.some((name) => name === ollamaModel || name === `${ollamaModel}:latest`);
    return found ? `Готова модель ${ollamaModel}` : `Модель ${ollamaModel} не найдена`;
  }

  async function rediarize() {
    if (!transcript || diarizing) return;
    diarizing = true;
    progress = 0;
    status = 'Пересчёт спикеров...';
    try {
      const updated = await invoke<Transcript>('rediarize', {
        transcript,
        speakerCount: speakerCount === 'auto' ? 0 : Number(speakerCount)
      });
      transcript = updated;
      library = await invoke<Transcript[]>('list_library');
      status = 'Спикеры обновлены';
      progress = 1;
    } catch (error) {
      status = `Ошибка спикеров: ${error}`;
    } finally {
      diarizing = false;
    }
  }

  async function generateChessReview() {
    if (!transcript || reviewBusy) return;
    reviewBusy = true;
    reviewStatus = 'Генерация шахматного разбора...';
    progress = 0;
    try {
      const review = await invoke<ChessReview>('generate_chess_review', {
        baseUrl: ollamaUrl,
        model: ollamaModel,
        transcript,
        start: reviewStart,
        end: reviewEnd,
        whiteName: reviewWhite,
        blackName: reviewBlack
      });
      transcript = { ...transcript, chess_review: review };
      reviewStatus = `Готово: ${review.result}. ${review.moves.length} ходов`;
      status = 'Шахматный разбор готов';
    } catch (error) {
      reviewStatus = `Ошибка: ${error}`;
      status = `Ошибка разбора: ${error}`;
    } finally {
      reviewBusy = false;
    }
  }

  async function renderChessReview() {
    if (!transcript || reviewBusy) return;
    reviewBusy = true;
    reviewStatus = 'Рендер шахматного клипа...';
    progress = 0;
    try {
      const path = await invoke<string>('render_chess_review', {
        transcript,
        title: currentTitle,
        smartCrop
      });
      reviewStatus = `Клип сохранён: ${path}`;
      status = 'Шахматный клип готов';
    } catch (error) {
      reviewStatus = `Ошибка: ${error}`;
      status = `Ошибка рендера: ${error}`;
    } finally {
      reviewBusy = false;
    }
  }

  function judgmentLabel(value: string): string {
    return judgmentMeta[value]?.label ?? value;
  }

  function judgmentColor(value: string): string {
    return judgmentMeta[value]?.color ?? '#95AF8A';
  }

  async function generateAnalysis() {
    if (!transcript || aiBusy) return;
    aiBusy = true;
    status = 'ИИ анализирует запись...';
    try {
      const analysis = await invoke<Analysis>('analyze_transcript', {
        baseUrl: ollamaUrl,
        model: ollamaModel,
        transcript
      });
      transcript = { ...transcript, analysis };
      status = 'ИИ готов';
    } catch (error) {
      status = `Ошибка ИИ: ${error}`;
    } finally {
      aiBusy = false;
    }
  }

  async function askChat() {
    if (!transcript || !chatQuestion.trim() || aiBusy) return;
    aiBusy = true;
    status = 'ИИ думает...';
    try {
      chatAnswer = await invoke<string>('chat_transcript', {
        baseUrl: ollamaUrl,
        model: ollamaModel,
        transcript,
        question: chatQuestion
      });
      status = 'Готово';
    } catch (error) {
      status = `Ошибка ИИ: ${error}`;
    } finally {
      aiBusy = false;
    }
  }

  async function installSpeakerModel() {
    if (speakerModelBusy) return;
    speakerModelBusy = true;
    status = 'Скачивание модели спикеров...';
    try {
      await invoke<string>('install_speaker_model');
      speakerModelInstalled = true;
      status = 'Модель спикеров установлена';
    } catch (error) {
      status = `Ошибка модели спикеров: ${error}`;
    } finally {
      speakerModelBusy = false;
    }
  }

  async function installYtdlp() {
    if (downloading) return;
    downloading = true;
    downloadStatus = 'Установка yt-dlp...';
    try {
      await invoke<string>('install_ytdlp');
      ytdlpInstalled = true;
      downloadStatus = 'yt-dlp установлен';
    } catch (error) {
      downloadStatus = `Ошибка: ${error}`;
    } finally {
      downloading = false;
    }
  }

  async function startDownload() {
    const url = downloadUrl.trim();
    if (!url || downloading) return;
    downloading = true;
    downloadStatus = 'Скачивание...';
    try {
      const path = await invoke<string>('download_url', {
        url,
        audioOnly: downloadAudioOnly
      });
      filePath = path;
      transcript = null;
      activeTab = 'overview';
      showDownload = false;
      status = 'Файл скачан';
    } catch (error) {
      downloadStatus = `Ошибка: ${error}`;
      status = `Ошибка скачивания: ${error}`;
    } finally {
      downloading = false;
    }
  }

  async function renderClip(start: number, end: number, title: string) {
    if (!transcript || clipBusy) return;
    clipBusy = true;
    clipStatus = 'Рендер клипа...';
    progress = 0;
    try {
      const path = await invoke<string>('render_clip', {
        transcript,
        start,
        end,
        title,
        smartCrop,
        style: clipStyle
      });
      clipStatus = `Готово: ${path}`;
      status = 'Клип сохранён';
    } catch (error) {
      clipStatus = `Ошибка: ${error}`;
      status = `Ошибка клипа: ${error}`;
    } finally {
      clipBusy = false;
    }
  }

  function finishOnboarding() {
    localStorage.setItem('murmur-onboarded', '1');
    showOnboarding = false;
  }

  async function openRecord() {
    showRecord = true;
    recordElapsed = 0;
    try {
      recordDevices = await invoke<string[]>('list_record_devices');
      if (!recordDevices.includes(recordDevice)) recordDevice = recordDevices[0] ?? '';
      if (systemDevice === recordDevice) systemDevice = '';
      status = recordDevices.length ? 'Выберите микрофон и начните запись' : 'Микрофоны не найдены';
    } catch (error) {
      status = `Ошибка: ${error}`;
    }
  }

  async function toggleRecording() {
    if (recording) {
      try {
        const result = await invoke<{
          path: string;
          mic: string | null;
          system: string | null;
          duration: number;
        }>('stop_recording');
        recording = false;
        if (recordTimer) clearInterval(recordTimer);
        showRecord = false;
        filePath = result.path;
        recordingPath = result.path;
        recordingMic = result.mic ?? '';
        recordingSystem = result.system ?? '';
        transcript = null;
        activeTab = 'overview';
        status = 'Запись сохранена — начинаю расшифровку';
        void transcribe();
      } catch (error) {
        status = `Ошибка записи: ${error}`;
      }
      return;
    }

    if (!recordDevice) return;
    try {
      await invoke('start_recording', { device: recordDevice, systemDevice: systemDevice || null });
      recording = true;
      recordElapsed = 0;
      recordTimer = setInterval(() => (recordElapsed += 1), 1000);
      status = 'Идёт запись';
    } catch (error) {
      status = `Ошибка записи: ${error}`;
    }
  }

  function formatTime(seconds?: number): string {
    if (seconds === undefined || !Number.isFinite(seconds)) return '—';
    const total = Math.max(0, Math.floor(seconds));
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor((total % 3600) / 60);
    const secs = total % 60;
    if (hours > 0) {
      return `${hours}:${String(minutes).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
    }
    return `${minutes}:${String(secs).padStart(2, '0')}`;
  }

  function formatDate(value: string): string {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return '—';
    return date.toLocaleString('ru-RU', {
      day: 'numeric',
      month: 'short',
      year: 'numeric',
      hour: '2-digit',
      minute: '2-digit'
    });
  }

  function languageName(code?: string): string {
    const names: Record<string, string> = {
      ru: 'Русский', en: 'English', uk: 'Українська', de: 'Deutsch', fr: 'Français',
      es: 'Español', it: 'Italiano', pl: 'Polski', pt: 'Português', nl: 'Nederlands',
      tr: 'Türkçe', ja: '日本語', ko: '한국어', zh: '中文', ar: 'العربية', hi: 'हिन्दी',
      da: 'Dansk', sv: 'Svenska', fi: 'Suomi', cs: 'Čeština'
    };
    if (!code) return '—';
    return names[code] ?? code.toUpperCase();
  }

  function languageLabelForLang(code: string): string {
    return code === 'auto' ? 'авто' : languageName(code);
  }

  function speakerColor(index?: number): string {
    if (index === undefined) return '#665EF5';
    return speakerPalette[index % speakerPalette.length];
  }

  function safeName(value: string): string {
    return value.replace(/[\\/:*?"<>|]/g, '_');
  }

  async function renameItem(item: Transcript) {
    const title = window.prompt('Новое название', item.title)?.trim();
    if (!title || title === item.title) return;
    try {
      await invoke('rename_transcript', { id: item.id, title });
      library = await invoke<Transcript[]>('list_library');
      if (transcript?.id === item.id) transcript = { ...transcript, title };
      status = 'Название изменено';
    } catch (error) {
      status = `Ошибка: ${error}`;
    }
  }

  async function deleteItem(item: Transcript) {
    const confirmed = await confirmDialog(`Удалить «${item.title}»?`, {
      title: 'Murmur',
      kind: 'warning',
      okLabel: 'Удалить',
      cancelLabel: 'Отмена'
    });
    if (!confirmed) return;
    try {
      await invoke('delete_transcript', { id: item.id });
      library = await invoke<Transcript[]>('list_library');
      if (transcript?.id === item.id) {
        transcript = null;
        filePath = '';
        activeTab = 'overview';
      }
      status = 'Запись удалена';
    } catch (error) {
      status = `Ошибка: ${error}`;
    }
  }
</script>

<svelte:head>
  <title>Murmur</title>
</svelte:head>

<div class="app" class:large-text={largeText}>
  <aside class="sidebar">
    <div class="sidebar-top">
      <div class="add-row">
        <button class="btn btn-primary add-btn" on:click={pickFile}>
          <Plus size={18} /> Добавить
        </button>
        <button class="btn btn-primary add-menu" on:click={pickFile} aria-label="Меню добавления">
          <ChevronDown size={18} />
        </button>
      </div>

      <div class="filter-chips">
        <button class="chip active">Все</button>
        <button class="chip"><Star size={14} /></button>
        <button class="chip"><Mic size={14} /></button>
        <button class="chip"><Film size={14} /></button>
        <button class="chip"><Music size={14} /></button>
      </div>

      <label class="search">
        <Search size={16} />
        <input placeholder="Поиск по всем записям" bind:value={searchQuery} />
      </label>
    </div>

    <div class="library">
      {#if library.length === 0 && !transcript}
        <div class="library-empty">Пока нет записей</div>
      {:else}
        <div class="section-label">Избранное</div>
        <button class="list-item" class:active={!transcript} on:click={startNew}>
          <span class="kind-tile audio"><Mic size={17} /></span>
          <span class="list-text">
            <span class="list-title">{currentTitle}</span>
            <span class="list-meta">{totalDuration} · {languageLabel}</span>
          </span>
          <Star size={14} class="star-on" />
          {#if transcript}
            <span
              class="item-delete"
              role="button"
              tabindex="0"
              aria-label="Переименовать"
              on:click|stopPropagation={() => renameItem(transcript!)}
              on:keydown|stopPropagation={(event) => { if (event.key === 'Enter') renameItem(transcript!); }}
            ><Pencil size={13} /></span>
            <span
              class="item-delete"
              role="button"
              tabindex="0"
              aria-label="Удалить запись"
              on:click|stopPropagation={() => deleteItem(transcript!)}
              on:keydown|stopPropagation={(event) => { if (event.key === 'Enter') deleteItem(transcript!); }}
            ><Trash2 size={13} /></span>
          {/if}
        </button>

        {#if library.length > 1}
          <div class="section-label">Сегодня</div>
          {#each library.filter((item) => item.id !== transcript?.id) as item (item.id)}
            <button
              class="list-item"
              on:click={() => {
                transcript = item;
                filePath = item.source_path;
                recordingPath = '';
                recordingMic = '';
                recordingSystem = '';
                activeTab = 'overview';
                transcriptView = 'segments';
                audioRepairId = '';
                reviewStart = 0;
                reviewEnd = Math.min(60, item.duration ?? 60);
                reviewStatus = '';
                status = 'Запись загружена';
                void preparePlayback();
              }}
            >
              <span class="kind-tile video"><Film size={17} /></span>
              <span class="list-text">
                <span class="list-title">{item.title}</span>
                <span class="list-meta">{formatTime(item.duration)} · {languageName(item.language)}</span>
              </span>
              <span
                class="item-delete"
                role="button"
                tabindex="0"
                aria-label="Переименовать"
                on:click|stopPropagation={() => renameItem(item)}
                on:keydown|stopPropagation={(event) => { if (event.key === 'Enter') renameItem(item); }}
              ><Pencil size={13} /></span>
              <span
                class="item-delete"
                role="button"
                tabindex="0"
                aria-label="Удалить запись"
                on:click|stopPropagation={() => deleteItem(item)}
                on:keydown|stopPropagation={(event) => { if (event.key === 'Enter') deleteItem(item); }}
              ><Trash2 size={13} /></span>
            </button>
          {/each}
        {/if}
      {/if}
    </div>

    <div class="sidebar-bottom">
      <button class="btn btn-ghost" on:click={openRecord}><span class="record-dot"></span> Запись</button>
      <button class="btn btn-ghost" on:click={() => { showDownload = true; downloadStatus = ''; progress = 0; }}><Download size={16} /> Загрузки</button>
      <button class="icon-btn" on:click={() => (showSettings = true)} aria-label="Настройки">
        <Settings size={18} />
      </button>
    </div>
  </aside>

  <main class="main">
    <header class="topbar">
      <div class="tabs">
        <button class:active={activeTab === 'overview'} on:click={() => (activeTab = 'overview')}>Обзор</button>
        <button class:active={activeTab === 'transcript'} on:click={() => (activeTab = 'transcript')}>Расшифровка</button>
        <button class:active={activeTab === 'clips'} on:click={() => (activeTab = 'clips')}>Клипы</button>
      </div>

      <div class="top-actions">
        <button class="icon-btn" title="ИИ-анализ" on:click={generateAnalysis} disabled={aiBusy}><Sparkles size={18} /></button>
        <button class="icon-btn text-icon" title="Размер текста" on:click={() => (largeText = !largeText)}>AA</button>
        <button class="icon-btn" title="Копировать" on:click={copyTranscript}><Copy size={18} /></button>
        <button class="icon-btn" title="Экспорт" on:click={exportTranscript}><Upload size={18} /></button>
        <button class="icon-btn" title="Настройки" on:click={() => (showSettings = true)}><Settings size={18} /></button>
        <label class="top-search">
          <Search size={15} />
          <input placeholder="Поиск" bind:value={searchQuery} />
        </label>
        <button class="icon-btn" title="Тема" on:click={toggleTheme}>
          {#if theme === 'dark'}<Sun size={18} />{:else}<Moon size={18} />{/if}
        </button>
      </div>
    </header>

    <div class="content">
      {#if !transcript}
        <div class="page new-page">
          <div class="new-head">
            <h1>Новая расшифровка</h1>
            <p>Всё распознаётся локально на вашем ПК — файлы никуда не отправляются</p>
          </div>

          <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
          <div
            class="dropzone"
            class:dragging
            class:busy
            role="button"
            tabindex="0"
            aria-label="Выбрать аудио или видео"
            on:click={pickFile}
            on:keydown={(event) => {
              if (event.key === 'Enter' || event.key === ' ') pickFile();
            }}
          >
            <div class="drop-icon"><Upload size={28} /></div>
            <h2>{busy ? 'Обработка...' : 'Перетащите аудио или видео'}</h2>
            <p>или нажмите, чтобы выбрать файл</p>
            <div class="format-chips">
              {#each ['MP3', 'M4A', 'WAV', 'MP4', 'MOV', 'OGG', 'FLAC'] as format}
                <span>{format}</span>
              {/each}
            </div>
            {#if filePath}
              <div class="drop-hint"><FileAudio size={14} /> {filePath}</div>
            {/if}
            {#if busy}
              <div class="progress-inline"><span style="width: {Math.round(progress * 100)}%"></span></div>
              <div class="processing-meta">{Math.round(progress * 100)}% · {status}</div>
            {/if}
          </div>

          <div class="quick-cards">
            <button class="quick-card" on:click={() => { showDownload = true; downloadStatus = ''; progress = 0; }}>
              <span class="quick-icon blue"><Link size={20} /></span>
              <span class="quick-text">
                <strong>Скачать по ссылке</strong>
                <span>YouTube, VK, Rutube и 1000+ сайтов</span>
              </span>
              <ChevronRight size={18} />
            </button>
            <button class="quick-card" on:click={openRecord}>
              <span class="quick-icon red"><Circle size={20} /></span>
              <span class="quick-text">
                <strong>Записать созвон</strong>
                <span>Zoom, Telegram, Meet, Discord</span>
              </span>
              <ChevronRight size={18} />
            </button>
          </div>

          <div class="settings-strip">
            <button class="settings-toggle" on:click={() => (showRecognition = !showRecognition)}>
              <ChevronDown size={16} class={showRecognition ? 'rotated' : ''} />
              <strong>Настройки распознавания</strong>
              <span>{selectedModel?.name ?? 'модель'} · {languageLabelForLang(lang)} · {threads} потоков</span>
            </button>
            {#if showRecognition}
              <div class="settings-body">
                <label class="field">
                  <span>Модель</span>
                  <select class="select" bind:value={modelId}>
                    {#each models as model}
                      <option value={model.id}>{model.name} — {model.size_mb} МБ</option>
                    {/each}
                  </select>
                </label>
                <label class="field">
                  <span>Язык речи</span>
                  <select class="select" bind:value={lang}>
                    <option value="auto">Определять автоматически</option>
                    <option value="ru">Русский</option>
                    <option value="en">English</option>
                    <option value="uk">Українська</option>
                    <option value="de">Deutsch</option>
                    <option value="fr">Français</option>
                    <option value="es">Español</option>
                    <option value="it">Italiano</option>
                    <option value="pl">Polski</option>
                    <option value="tr">Türkçe</option>
                    <option value="ja">日本語</option>
                    <option value="zh">中文</option>
                  </select>
                </label>
                <label class="field">
                  <span>Спикеры</span>
                  <select class="select" bind:value={speakerCount}>
                    <option value="auto">Определять автоматически</option>
                    <option value="1">1 спикер</option>
                    <option value="2">2 спикера</option>
                    <option value="3">3 спикера</option>
                    <option value="4">4 спикера</option>
                    <option value="5">5 спикеров</option>
                    <option value="6">6 спикеров</option>
                  </select>
                </label>
                <label class="field">
                  <span>Словарь имён</span>
                  <input class="text-input" bind:value={asrPrompt} placeholder="Вяземский, Пушкин, переписка" />
                </label>
                <label class="field">
                  <span>Потоки CPU: {threads}</span>
                  <input type="range" min="1" max="16" bind:value={threads} />
                </label>
              </div>
            {/if}
          </div>

          <div class="new-actions">
            {#if !modelInstalled}
              <button class="btn btn-ghost" on:click={downloadModel} disabled={busy}>
                <Download size={16} /> Скачать модель
              </button>
            {/if}
            {#if !whisperInstalled}
              <button class="btn btn-ghost" on:click={installWhisper} disabled={busy}>
                <Download size={16} /> Установить whisper.cpp
              </button>
            {/if}
            <button class="btn btn-primary" on:click={transcribe} disabled={!filePath || busy}>
              <Sparkles size={16} /> {busy ? 'Расшифровка...' : 'Расшифровать'}
            </button>
          </div>
        </div>
      {:else if activeTab === 'overview'}
        <div class="page">
          <div class="page-head">
            <div>
              <h1>{currentTitle}</h1>
              <div class="meta-row">
                <span class="chip"><Clock size={14} />{formatDate(transcript.created_at)}</span>
                <span class="chip">{totalDuration}</span>
                <span class="chip"><Globe size={14} />{languageLabel}</span>
                <span class="chip"><HardDrive size={14} />{selectedModel?.name ?? transcript.model}</span>
                <span class="chip accent">локально</span>
              </div>
            </div>
            <div class="page-actions">
              <button class="btn btn-ghost" on:click={transcribe} disabled={busy || !filePath}>
                <RefreshCw size={16} /> Повторить
              </button>
            </div>
          </div>

          <section class="card summary-card">
            <div class="card-head">
              <span class="section-title"><Sparkles size={14} /> Кратко</span>
              <div class="card-actions">
                <button class="btn btn-ghost btn-sm" on:click={generateAnalysis} disabled={aiBusy}>
                  <Sparkles size={14} /> {transcript.analysis ? 'Обновить' : 'Сгенерировать ИИ'}
                </button>
                <button class="icon-btn" title="Копировать" on:click={copyTranscript}><Copy size={16} /></button>
              </div>
            </div>
            <p class="summary-text">
              {transcript.analysis?.summary || segments.slice(0, 3).map((segment) => segment.text).join(' ') || 'Текст появится после расшифровки.'}
            </p>
            {#if !transcript.analysis}
              <div class="ai-note">{ollamaReadyText()} · {ollamaUrl}</div>
            {/if}
          </section>

          <div class="grid-2">
            <section class="card">
              <div class="card-head"><span class="section-title"><ListMusic size={14} /> Главное</span></div>
              <ul class="bullet-list">
                {#if transcript.analysis?.key_points?.length}
                  {#each transcript.analysis.key_points as point}<li>{point}</li>{/each}
                {:else}
                  {#each segments.slice(0, 3) as segment}<li>{segment.text}</li>{/each}
                  {#if segments.length === 0}<li>Нет данных</li>{/if}
                {/if}
              </ul>
            </section>
            <section class="card">
              <div class="card-head"><span class="section-title"><Check size={14} /> Задачи и договорённости</span></div>
              <ul class="check-list">
                {#if transcript.analysis?.action_items?.length}
                  {#each transcript.analysis.action_items as item}<li><span class="check-dot"></span> {item}</li>{/each}
                {:else}
                  <li><span class="check-dot"></span> Подключить Ollama для автоматических задач</li>
                  <li><span class="check-dot"></span> Проверить имена спикеров</li>
                {/if}
              </ul>
            </section>
          </div>

          <section class="card">
            <div class="card-head">
              <span class="section-title"><ListMusic size={14} /> Главы</span>
              <span class="link">Таймкоды для YouTube</span>
            </div>
            <div class="chapters">
              {#if transcript.analysis?.chapters?.length}
                {#each transcript.analysis.chapters as chapter}
                  <button class="chapter" on:click={() => jumpTo(chapter.start)}>
                    <span class="chapter-time">{formatTime(chapter.start)}</span>
                    <span class="chapter-title">{chapter.title}</span>
                    <Play size={14} />
                  </button>
                {/each}
              {:else}
                {#each segments.slice(0, 5) as segment}
                  <button class="chapter" on:click={() => jumpTo(segment.start)}>
                    <span class="chapter-time">{formatTime(segment.start)}</span>
                    <span class="chapter-title">{segment.text.slice(0, 90)}</span>
                    <Play size={14} />
                  </button>
                {/each}
                {#if segments.length === 0}<div class="muted">Главы появятся после расшифровки</div>{/if}
              {/if}
            </div>
          </section>

          <section class="card">
            <div class="card-head"><span class="section-title"><Users size={14} /> Кто сколько говорил</span></div>
            <div class="speaker-bar">
              {#each speakerStats as stat}
                <span style="width: {stat.percent}%; background: {speakerColor(stat.speaker)}"></span>
              {/each}
            </div>
            <div class="speaker-legend">
              {#each speakerStats as stat}
                <span><i class="dot" style="background: {speakerColor(stat.speaker)}"></i> Спикер {stat.speaker + 1} · {formatTime(stat.time)}</span>
              {/each}
            </div>
            {#if speakerStats.length === 0}
              <div class="ai-note">Спикеры появятся после расшифровки записи созвона.</div>
            {/if}
          </section>

          <section class="card">
            <div class="card-head"><span class="section-title"><Sparkles size={14} /> Чат с записью</span></div>
            <div class="chat-row">
              <input
                class="chat-input"
                bind:value={chatQuestion}
                placeholder="Какие решения приняли?"
                on:keydown={(event) => {
                  if (event.key === 'Enter') askChat();
                }}
              />
              <button class="btn btn-primary" on:click={askChat} disabled={aiBusy || !chatQuestion.trim()}>
                Спросить
              </button>
            </div>
            {#if chatAnswer}<p class="summary-text chat-answer">{chatAnswer}</p>{/if}
          </section>
        </div>
      {:else if activeTab === 'transcript'}
        <div class="page">
          <div class="page-head">
            <div>
              <h1>Расшифровка</h1>
              <div class="meta-row">
                <span class="chip">{segments.length} сегментов</span>
                <span class="chip">{wordCount} слов</span>
                <span class="chip"><Globe size={14} />{languageLabel}</span>
              </div>
            </div>
            <div class="page-actions">
              <select class="select compact" bind:value={speakerCount} title="Количество спикеров">
                <option value="auto">Спикеры: авто</option>
                <option value="1">1 спикер</option>
                <option value="2">2 спикера</option>
                <option value="3">3 спикера</option>
                <option value="4">4 спикера</option>
                <option value="5">5 спикеров</option>
                <option value="6">6 спикеров</option>
              </select>
              <button class="btn btn-ghost" on:click={rediarize} disabled={diarizing}>
                <Users size={16} /> Пересчитать
              </button>
              <select class="select compact" bind:value={exportFormat}>
                <option value="srt">SRT</option>
                <option value="vtt">WebVTT</option>
                <option value="txt">TXT</option>
                <option value="txt-timed">TXT с таймкодами</option>
                <option value="md">Markdown</option>
                <option value="json">JSON</option>
              </select>
              <button class="btn btn-primary" on:click={exportTranscript}><Download size={16} /> Сохранить</button>
            </div>
          </div>

          <div class="segment-tabs">
            <button class:active={transcriptView === 'segments'} on:click={() => (transcriptView = 'segments')}>Сегменты</button>
            <button class:active={transcriptView === 'speakers'} on:click={() => (transcriptView = 'speakers')} disabled={segments.length === 0}>Спикеры</button>
            <button class:active={transcriptView === 'text'} on:click={() => (transcriptView = 'text')} disabled={segments.length === 0}>Текст</button>
          </div>

          {#if diarizing}
            <div class="progress-inline wide"><span style="width: {Math.round(progress * 100)}%"></span></div>
            <div class="processing-meta">{Math.round(progress * 100)}% · {status}</div>
          {/if}

          {#if transcriptView === 'segments'}
            <label class="search wide">
              <Search size={16} />
              <input placeholder="Поиск по тексту" bind:value={searchQuery} />
            </label>

            <div class="transcript">
              {#each filteredSegments as segment}
                <div class="segment" class:active={currentTime >= segment.start && currentTime < segment.end}>
                  <button class="segment-time" on:click={() => seekTo(segment.start)}>{formatTime(segment.start)}</button>
                  <div class="segment-body">
                    <div class="segment-text">
                      {#if segment.words?.length && currentTime >= segment.start && currentTime < segment.end}
                        {#each segment.words as word}<span class="word" class:lit={currentTime >= word.start && currentTime < word.end}>{word.text}</span>{/each}
                      {:else}
                        {segment.text}
                      {/if}
                    </div>
                    {#if segment.speaker !== undefined}
                      <span class="segment-speaker" style="color: {speakerColor(segment.speaker)}">Спикер {segment.speaker + 1}</span>
                    {/if}
                  </div>
                </div>
              {/each}
              {#if filteredSegments.length === 0}
                <div class="muted center">Ничего не найдено</div>
              {/if}
            </div>
          {:else if transcriptView === 'speakers'}
            <div class="speaker-view">
              {#each speakerGroups as group}
                <section class="card speaker-card">
                  <div class="card-head">
                    <span class="section-title" style="color: {speakerColor(group.speaker)}"><Users size={14} /> Спикер {group.speaker + 1}</span>
                    <span class="muted">{group.segments.length} реплик · {formatTime(group.time)}</span>
                  </div>
                  {#each group.segments as segment}
                    <button class="speaker-line" on:click={() => seekTo(segment.start)}>
                      <span class="chapter-time">{formatTime(segment.start)}</span>
                      <span>{segment.text}</span>
                    </button>
                  {/each}
                </section>
              {/each}
              {#if speakerGroups.length === 0}
                <div class="muted center">Спикеры не определены</div>
              {/if}
            </div>
          {:else}
            <section class="card text-view">
              <pre>{segments.map((segment) => segment.text).join('\n\n')}</pre>
            </section>
          {/if}
        </div>
      {:else}
        <div class="page clips-page">
          <div class="page-header">
            <div>
              <h1>Клипы</h1>
              <div class="page-meta">Вертикальные 1080×1920 · субтитры вшиваются в видео</div>
            </div>
            <div class="page-actions">
              <button class="btn btn-ghost" on:click={generateAnalysis} disabled={aiBusy || !transcript}>
                <Sparkles size={16} /> Найти моменты
              </button>
            </div>
          </div>

          {#if !transcript}
            <section class="card"><p class="muted">Сначала расшифруйте запись.</p></section>
          {:else}
            {#if transcript.analysis?.highlights?.length}
              <div class="clip-grid">
                {#each transcript.analysis.highlights as highlight}
                  <section class="card clip-card">
                    <div class="clip-head">
                      <span class="chip accent">{highlight.score}/10</span>
                      <span class="muted">{formatTime(highlight.start)}–{formatTime(highlight.end)}</span>
                    </div>
                    <h3>{highlight.title}</h3>
                    <p class="muted">{highlight.hook}</p>
                    <button
                      class="btn btn-primary"
                      on:click={() => renderClip(highlight.start, highlight.end, highlight.title)}
                      disabled={clipBusy}
                    >
                      <Download size={16} /> Скачать клип
                    </button>
                  </section>
                {/each}
              </div>
            {:else}
              <section class="card">
                <p class="muted">ИИ ещё не выбрал моменты. Нажмите «Найти моменты» — нужен Ollama.</p>
              </section>
            {/if}

            <section class="card">
              <div class="card-head">
                <span class="section-title"><Swords size={14} /> Шахматный разбор</span>
                <span class="muted">4–14 реплик · GPT-OSS · без голоса</span>
              </div>
              <div class="clip-range">
                <label class="field">
                  <span>Начало, сек</span>
                  <input class="text-input" type="number" min="0" bind:value={reviewStart} />
                </label>
                <label class="field">
                  <span>Конец, сек</span>
                  <input class="text-input" type="number" min="1" bind:value={reviewEnd} />
                </label>
                <label class="field">
                  <span>Белые</span>
                  <input class="text-input" bind:value={reviewWhite} placeholder="Спикер 1" />
                </label>
                <label class="field">
                  <span>Чёрные</span>
                  <input class="text-input" bind:value={reviewBlack} placeholder="Спикер 2" />
                </label>
                <button
                  class="btn btn-primary"
                  on:click={generateChessReview}
                  disabled={reviewBusy || !transcript}
                >
                  <Swords size={16} /> Сгенерировать разбор
                </button>
              </div>
              {#if reviewBusy}
                <div class="progress-inline wide"><span style="width: {Math.round(progress * 100)}%"></span></div>
                <div class="processing-meta">{Math.round(progress * 100)}% · {reviewStatus}</div>
              {:else if reviewStatus}
                <p class="hint" class:error={reviewStatus.startsWith('Ошибка')}>{reviewStatus}</p>
              {/if}

              {#if transcript.chess_review}
                <div class="review-summary">
                  <strong>{transcript.chess_review.result}</strong>
                  <span>{transcript.chess_review.white_name} — {transcript.chess_review.black_name}</span>
                  <span class="muted">{transcript.chess_review.moves.length} ходов</span>
                </div>
                <div class="review-table">
                  {#each transcript.chess_review.moves as move}
                    <button class="review-row" on:click={() => seekTo(move.start)}>
                      <span class="review-index">{move.index + 1}</span>
                      <span class="review-san">{move.san}</span>
                      <span class="judgment-chip" style="background: {judgmentColor(move.judgment)}">
                        {judgmentLabel(move.judgment)}
                      </span>
                      <span class="eval-mini"><span style="width: {move.win_pct_white}%"></span></span>
                      <span class="review-comment">{move.comment}</span>
                    </button>
                  {/each}
                </div>
                <button class="btn btn-primary review-render" on:click={renderChessReview} disabled={reviewBusy}>
                  <Download size={16} /> Собрать клип
                </button>
              {/if}
            </section>

            <section class="card">
              <div class="card-head"><span class="section-title"><Film size={14} /> Свой отрезок</span></div>
              <div class="clip-range">
                <label class="field">
                  <span>Начало, сек</span>
                  <input class="text-input" type="number" min="0" bind:value={clipStart} />
                </label>
                <label class="field">
                  <span>Конец, сек</span>
                  <input class="text-input" type="number" min="1" bind:value={clipEnd} />
                </label>
                <label class="field clip-style">
                  <span>Субтитры</span>
                  <select class="select" bind:value={clipStyle}>
                    <option value="karaoke">Караоке</option>
                    <option value="bold">Жирный</option>
                    <option value="neon">Неон</option>
                    <option value="minimal">Минимал</option>
                  </select>
                </label>
                <label class="check-row">
                  <input type="checkbox" bind:checked={smartCrop} />
                  Умный кроп по лицу
                </label>
                <button
                  class="btn btn-primary"
                  on:click={() => renderClip(clipStart, clipEnd, currentTitle)}
                  disabled={clipBusy || clipEnd <= clipStart}
                >
                  <Download size={16} /> Сделать клип
                </button>
              </div>
              {#if clipStatus}<p class="hint">{clipStatus}</p>{/if}
            </section>
          {/if}
        </div>
      {/if}
    </div>
  </main>

  <footer class="player">
    <audio
      class="hidden-audio"
      bind:this={audio}
      src={audioSrc || undefined}
      preload="metadata"
      on:canplay={() => { if (status === 'Не удалось открыть аудиофайл') status = 'Запись загружена'; }}
      on:timeupdate={onTimeUpdate}
      on:loadedmetadata={onLoadedMetadata}
      on:ended={() => { playing = false; stopClock(); }}
      on:error={onAudioError}
    ></audio>
    <div class="player-left">
      <button class="icon-btn" on:click={() => seekBy(-5)} disabled={!audioSrc} aria-label="Назад 5 секунд">
        <SkipBack size={18} />
      </button>
      <button class="play-btn" on:click={togglePlay} disabled={!audioSrc} aria-label={playing ? 'Пауза' : 'Играть'}>
        {#if playing}<Pause size={18} />{:else}<Play size={18} />{/if}
      </button>
      <button class="icon-btn" on:click={() => seekBy(5)} disabled={!audioSrc} aria-label="Вперёд 5 секунд">
        <SkipForward size={18} />
      </button>
    </div>
    <div class="waveform">
      {#each bars as bar}<span style="height: {bar}%"></span>{/each}
    </div>
    <div class="player-right">
      <span class="time">{formatTime(currentTime)} / {formatTime(audioDuration || transcript?.duration)}</span>
      <span class="speed">1x</span>
      <button class="icon-btn" disabled aria-label="Очередь"><ListMusic size={18} /></button>
    </div>
  </footer>
</div>

{#if busy || aiBusy || downloading || clipBusy || speakerModelBusy || diarizing || reviewBusy || status.startsWith('Ошибка') || status.startsWith('Не удалось')}
  <div class="toast" class:error={status.startsWith('Ошибка') || status.startsWith('Не удалось')}>{status}</div>
{/if}

{#if showSettings}
  <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
  <div class="modal-backdrop" on:click={() => (showSettings = false)}>
    <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
    <div class="modal" on:click|stopPropagation>
      <div class="modal-head">
        <h2>Настройки</h2>
        <button class="icon-btn" on:click={() => (showSettings = false)} aria-label="Закрыть"><X size={18} /></button>
      </div>

      <div class="settings-grid">
        <section>
          <div class="section-title">Модель распознавания</div>
          <select class="select" bind:value={modelId}>
            {#each models as model}
              <option value={model.id}>{model.name} — {model.size_mb} МБ {model.installed ? '✓' : ''}</option>
            {/each}
          </select>
          <p class="hint">{selectedModel?.note ?? 'Модель ещё не выбрана'}</p>
          {#if modelInstalled}
            <span class="ok"><Check size={14} /> Установлена</span>
          {:else}
            <button class="btn btn-primary" on:click={downloadModel} disabled={busy}>
              <Download size={16} /> Скачать модель
            </button>
          {/if}
        </section>

        <section>
          <div class="section-title">Инструменты</div>
          <div class="tool-row">
            <span>whisper.cpp</span>
            {#if whisperInstalled}
              <span class="ok"><Check size={14} /> Готов</span>
            {:else}
              <button class="btn btn-ghost" on:click={installWhisper} disabled={busy}>Установить</button>
            {/if}
          </div>
          <div class="tool-row">
            <span>FFmpeg</span>
            <span class="mono">{ffmpegPath || 'не найден'}</span>
          </div>
        </section>

        <section>
          <div class="section-title">Внешний вид</div>
          <div class="segmented">
            <button class:active={theme === 'dark'} on:click={() => { theme = 'dark'; applyTheme(); }}>
              <Moon size={14} /> Тёмная
            </button>
            <button class:active={theme === 'light'} on:click={() => { theme = 'light'; applyTheme(); }}>
              <Sun size={14} /> Светлая
            </button>
          </div>
        </section>

        <section>
          <div class="section-title">Производительность</div>
          <label class="range-label">
            Потоки CPU: {threads}
            <input type="range" min="1" max="16" bind:value={threads} />
          </label>
        </section>

        <section>
          <div class="section-title">Спикеры</div>
          {#if speakerModelInstalled}
            <span class="ok"><Check size={14} /> Нейромодель установлена</span>
            <p class="hint">ECAPA-TDNN определяет двух спикеров офлайн. Для созвонов лучше писать две дорожки.</p>
          {:else}
            <button class="btn btn-primary" on:click={installSpeakerModel} disabled={speakerModelBusy}>
              <Download size={16} /> Скачать модель спикеров
            </button>
            <p class="hint">~45 МБ, один раз. Pyannote + Titanet, офлайн.</p>
          {/if}
        </section>

        <section>
          <div class="section-title">Локальный ИИ (Ollama)</div>
          <label class="field">
            <span>URL</span>
            <input class="text-input" bind:value={ollamaUrl} />
          </label>
          <label class="field">
            <span>Модель</span>
            {#if ollamaModels.length > 0}
              <select class="select" bind:value={ollamaModel}>
                {#if !ollamaModels.includes(ollamaModel)}<option value={ollamaModel}>{ollamaModel}</option>{/if}
                {#each ollamaModels as name}
                  <option value={name}>{name}</option>
                {/each}
              </select>
            {:else}
              <input class="text-input" bind:value={ollamaModel} />
            {/if}
          </label>
          <button class="btn btn-ghost" on:click={() => checkOllama(false)} disabled={aiBusy}>
            <RefreshCw size={16} /> Проверить
          </button>
          <p class="hint">{ollamaReadyText()}</p>
        </section>
      </div>

      <div class="modal-footer">
        <span class="muted">{status}</span>
        <div class="progress-mini">
          <span style="width: {Math.round(progress * 100)}%"></span>
        </div>
      </div>
    </div>
  </div>
{/if}

{#if showDownload}
  <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
  <div class="modal-backdrop" on:click={() => (showDownload = false)}>
    <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
    <div class="modal download-modal" on:click|stopPropagation>
      <div class="modal-head">
        <h2>Скачать по ссылке</h2>
        <button class="icon-btn" on:click={() => (showDownload = false)} aria-label="Закрыть"><X size={18} /></button>
      </div>

      <div class="settings-grid">
        <section>
          <div class="section-title">Ссылка</div>
          <input class="text-input" bind:value={downloadUrl} placeholder="https://..." />
          <div class="segmented">
            <button class:active={downloadAudioOnly} on:click={() => (downloadAudioOnly = true)}>Только звук</button>
            <button class:active={!downloadAudioOnly} on:click={() => (downloadAudioOnly = false)}>Видео MP4</button>
          </div>
          {#if ytdlpInstalled}
            <span class="ok"><Check size={14} /> yt-dlp готов</span>
          {:else}
            <button class="btn btn-ghost" on:click={installYtdlp} disabled={downloading}>
              <Download size={16} /> Установить yt-dlp
            </button>
          {/if}
        </section>

        <section>
          <div class="section-title">Статус</div>
          <p class="hint">{downloadStatus || 'Вставь ссылку и выбери формат'}</p>
          <div class="progress-inline">
            <span style="width: {Math.round(progress * 100)}%"></span>
          </div>
        </section>
      </div>

      <div class="modal-footer">
        <span class="muted">Папка: Загрузки/Murmur</span>
        <button
          class="btn btn-primary"
          on:click={startDownload}
          disabled={downloading || !downloadUrl.trim() || !ytdlpInstalled}
        >
          <Download size={16} /> Скачать
        </button>
      </div>
    </div>
  </div>
{/if}

{#if showRecord}
  <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
  <div class="modal-backdrop" on:click={() => { if (!recording) showRecord = false; }}>
    <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
    <div class="modal record-modal" on:click|stopPropagation>
      <div class="modal-head">
        <h2>Запись</h2>
        <button class="icon-btn" on:click={() => (showRecord = false)} disabled={recording} aria-label="Закрыть"><X size={18} /></button>
      </div>

      <div class="settings-grid">
        <section>
          <div class="section-title">Микрофон</div>
          <select class="select" bind:value={recordDevice} disabled={recording || recordDevices.length === 0}>
            {#each recordDevices as device}
              <option value={device}>{device}</option>
            {/each}
          </select>
          <p class="hint">Пишется выбранный микрофон. Системный звук — через «Stereo Mix» или виртуальное устройство.</p>
          {#if recordDevices.length === 0}
            <p class="hint">Микрофоны не найдены. Разрешите доступ к микрофону в параметрах Windows.</p>
          {/if}
        </section>

        <section>
          <div class="section-title">Второй источник (собеседник)</div>
          <select class="select" bind:value={systemDevice} disabled={recording || recordDevices.length === 0}>
            <option value="">Только микрофон</option>
            <option value="__loopback__">Системный звук (loopback)</option>
            {#each recordDevices as device}
              <option value={device}>{device}</option>
            {/each}
          </select>
          <p class="hint">«Системный звук» захватывает всё, что играет в наушниках или колонках. Дорожки расшифруются отдельно и получат разных спикеров.</p>
        </section>

        <section>
          <div class="section-title">Длительность</div>
          <div class="record-time" class:live={recording}>{formatTime(recordElapsed)}</div>
          <p class="hint">{recording ? 'Идёт запись — нажмите «Остановить», когда закончите' : 'Нажмите «Начать запись»'}</p>
        </section>
      </div>

      <div class="modal-footer">
        <span class="muted">Файл: %APPDATA%\Murmur\recordings</span>
        <button class="btn btn-primary" class:record-stop={recording} on:click={toggleRecording} disabled={!recordDevice && !recording}>
          {#if recording}<Square size={16} /> Остановить{:else}<Circle size={16} /> Начать запись{/if}
        </button>
      </div>
    </div>
  </div>
{/if}

{#if showOnboarding}
  <div class="modal-backdrop">
    <div class="modal onboarding">
      <div class="onboarding-head">
        <div class="drop-icon"><Mic size={26} /></div>
        <h2>Добро пожаловать в Murmur</h2>
        <p>Локальная расшифровка и ИИ-разбор записей. Всё считается на этом компьютере.</p>
      </div>

      <div class="onboarding-steps">
        <div class="onboarding-step">
          <span class="step-num">1</span>
          <div class="step-text">
            <strong>Движок whisper.cpp</strong>
            <span>Распознавание речи без интернета</span>
          </div>
          {#if whisperInstalled}
            <span class="ok"><Check size={14} /> Готов</span>
          {:else}
            <button class="btn btn-ghost btn-sm" on:click={installWhisper} disabled={busy}>Установить</button>
          {/if}
        </div>

        <div class="onboarding-step">
          <span class="step-num">2</span>
          <div class="step-text">
            <strong>Модель распознавания</strong>
            <span>small — баланс скорости и качества</span>
          </div>
          {#if modelInstalled}
            <span class="ok"><Check size={14} /> Готово</span>
          {:else}
            <button class="btn btn-ghost btn-sm" on:click={downloadModel} disabled={busy}>Скачать</button>
          {/if}
        </div>

        <div class="onboarding-step">
          <span class="step-num">3</span>
          <div class="step-text">
            <strong>Локальный ИИ (необязательно)</strong>
            <span>Ollama даёт сводку, главы, задачи и клипы</span>
          </div>
          {#if ollamaModels.length > 0}
            <span class="ok"><Check size={14} /> Подключён</span>
          {:else}
            <span class="muted">Позже</span>
          {/if}
        </div>
      </div>

      <div class="modal-footer">
        <button class="btn btn-ghost" on:click={finishOnboarding}>Пропустить</button>
        <button class="btn btn-primary" on:click={finishOnboarding}>Начать</button>
      </div>
    </div>
  </div>
{/if}
