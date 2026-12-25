/**
 * Pure, testable playback & error-recovery controller for PageMaster narration.
 * Enforces:
 * - Honest states: not-yet-generated, missing-audio, load-failed, playback-failed, speech-unavailable.
 * - Mutual exclusion between recorded `<audio>` playback and device-voice `speechSynthesis`.
 * - Monotonic generation guards so stale async audio loads or late cancelled-utterance callbacks
 *   never clobber the active page or active word highlight.
 * - Preserves `PageNarrationStatus.freshness` (`current | stale | unverified | none`) verbatim.
 */
import {
  buildSpokenWindow,
  resolveWordIndexAtCharOffset,
  type SpokenWindow,
} from "./wordNarration";

export type NativeAudioFormat = "wav" | "mp3" | "ogg" | "m4a" | "webm";
export type NarrationFreshness = "none" | "current" | "stale" | "unverified";

export type NarrationStatus =
  | "idle-not-generated"
  | "loading"
  | "ready"
  | "playing-recorded"
  | "paused-recorded"
  | "speaking-device-voice"
  | "missing-audio"
  | "error-load-failed"
  | "error-playback-failed"
  | "error-speech-unavailable";

export interface AudioPort {
  src: string | null;
  currentTime: number;
  paused: boolean;
  load(): void;
  play(): Promise<void>;
  pause(): void;
  setOnEnded(cb: () => void): void;
}

export interface SpeechUtteranceHandle {
  text: string;
  onBoundary?: (charIndex: number) => void;
  onEnd?: () => void;
  onError?: () => void;
}

export interface SpeechPort {
  speak(handle: SpeechUtteranceHandle): void;
  cancel(): void;
}

export interface LoadNarrationPageInput {
  pageId: string;
  words: string[];
  audioFile: string | null;
  freshness: NarrationFreshness;
}

export interface NarrationSnapshot {
  status: NarrationStatus;
  pageId: string | null;
  audioFile: string | null;
  audioFormat: NativeAudioFormat | null;
  audioUri: string | null;
  freshness: NarrationFreshness;
  freshnessNotice: string | null;
  activeWordIndex: number | null;
  errorMessage: string | null;
}

export interface NarrationControllerDeps {
  audio: AudioPort;
  speech: SpeechPort | null;
  loadAudio: (pageId: string) => Promise<string | null>;
  onChange?: (snapshot: NarrationSnapshot) => void;
}

const SUPPORTED_AUDIO_FORMATS = new Set<string>(["wav", "mp3", "ogg", "m4a", "webm"]);

export function detectAudioFormat(filename: string | null): NativeAudioFormat | null {
  if (!filename) return null;
  const dot = filename.lastIndexOf(".");
  if (dot < 0 || dot === filename.length - 1) return null;
  const ext = filename.slice(dot + 1).toLowerCase();
  return SUPPORTED_AUDIO_FORMATS.has(ext) ? (ext as NativeAudioFormat) : null;
}

function freshnessNoticeFor(freshness: NarrationFreshness): string | null {
  if (freshness === "stale") {
    return "Narration may be out of date (page text changed since this audio was attached).";
  }
  if (freshness === "unverified") {
    return "Narration status is unverified (missing or mismatched narration metadata).";
  }
  return null;
}

export function createNarrationController(deps: NarrationControllerDeps) {
  let pageGeneration = 0;
  let utteranceGeneration = 0;
  let currentWords: string[] = [];
  let activeWindow: SpokenWindow | null = null;

  let snapshot: NarrationSnapshot = {
    status: "idle-not-generated",
    pageId: null,
    audioFile: null,
    audioFormat: null,
    audioUri: null,
    freshness: "none",
    freshnessNotice: null,
    activeWordIndex: null,
    errorMessage: null,
  };

  function emit(patch: Partial<NarrationSnapshot>) {
    snapshot = { ...snapshot, ...patch };
    deps.onChange?.(snapshot);
  }

  function stopSpeechInternal() {
    const wasActive = activeWindow !== null || snapshot.status === "speaking-device-voice";
    utteranceGeneration += 1;
    activeWindow = null;
    if (wasActive && deps.speech) {
      try {
        deps.speech.cancel();
      } catch {
        // Optional speech teardown must never throw.
      }
    }
  }

  function stopRecordedInternal() {
    deps.audio.pause();
    deps.audio.currentTime = 0;
  }

  deps.audio.setOnEnded(() => {
    if (snapshot.status === "playing-recorded") {
      emit({ status: "ready", activeWordIndex: null });
    }
  });

  async function loadPage(input: LoadNarrationPageInput): Promise<void> {
    const myGen = ++pageGeneration;
    stopSpeechInternal();
    stopRecordedInternal();
    currentWords = [...input.words];

    const audioFormat = detectAudioFormat(input.audioFile);
    const freshnessNotice = freshnessNoticeFor(input.freshness);

    if (!input.audioFile) {
      deps.audio.src = null;
      emit({
        status: "idle-not-generated",
        pageId: input.pageId,
        audioFile: null,
        audioFormat: null,
        audioUri: null,
        freshness: input.freshness,
        freshnessNotice,
        activeWordIndex: null,
        errorMessage: null,
      });
      return;
    }

    emit({
      status: "loading",
      pageId: input.pageId,
      audioFile: input.audioFile,
      audioFormat,
      audioUri: null,
      freshness: input.freshness,
      freshnessNotice,
      activeWordIndex: null,
      errorMessage: null,
    });

    try {
      const uri = await deps.loadAudio(input.pageId);
      if (myGen !== pageGeneration) return;
      if (!uri) {
        deps.audio.src = null;
        emit({
          status: "missing-audio",
          audioUri: null,
          errorMessage: `Recorded audio file (${input.audioFile}) is missing from local storage.`,
        });
        return;
      }
      deps.audio.src = uri;
      deps.audio.load();
      emit({
        status: "ready",
        audioUri: uri,
        errorMessage: null,
      });
    } catch (e: unknown) {
      if (myGen !== pageGeneration) return;
      const msg = e instanceof Error ? e.message : String(e);
      deps.audio.src = null;
      emit({
        status: "error-load-failed",
        audioUri: null,
        errorMessage: `Could not load narration audio: ${msg}`,
      });
    }
  }

  async function playRecorded(): Promise<void> {
    stopSpeechInternal();
    if (!snapshot.audioUri) {
      emit({
        status: snapshot.audioFile ? "missing-audio" : "idle-not-generated",
        activeWordIndex: null,
        errorMessage: snapshot.audioFile
          ? "Recorded audio is unavailable for this page."
          : "No narration has been recorded or generated for this page yet.",
      });
      return;
    }
    const myGen = pageGeneration;
    try {
      await deps.audio.play();
      if (myGen !== pageGeneration) return;
      emit({
        status: "playing-recorded",
        activeWordIndex: null,
        errorMessage: null,
      });
    } catch (e: unknown) {
      if (myGen !== pageGeneration) return;
      const msg = e instanceof Error ? e.message : String(e);
      emit({
        status: "error-playback-failed",
        activeWordIndex: null,
        errorMessage: `Could not play recorded narration: ${msg}`,
      });
    }
  }

  function pauseRecorded(): void {
    if (snapshot.status !== "playing-recorded") return;
    deps.audio.pause();
    emit({ status: "paused-recorded" });
  }

  function speakFromWord(fromIndex: number): void {
    deps.audio.pause();
    stopSpeechInternal();
    if (!deps.speech) {
      emit({
        status: "error-speech-unavailable",
        activeWordIndex: null,
        errorMessage: "Device voice narration is unavailable in this environment.",
      });
      return;
    }
    const win = buildSpokenWindow(currentWords, fromIndex);
    if (!win.text) {
      emit({ activeWordIndex: null });
      return;
    }
    activeWindow = win;
    const myPageGen = pageGeneration;
    const myUtterGen = utteranceGeneration;
    const initialWord = win.spans[0]?.wordIndex ?? null;

    const handle: SpeechUtteranceHandle = {
      text: win.text,
      onBoundary(charIndex: number) {
        if (myPageGen !== pageGeneration || myUtterGen !== utteranceGeneration || !activeWindow) {
          return;
        }
        const resolved = resolveWordIndexAtCharOffset(activeWindow, charIndex);
        if (resolved !== null) {
          emit({ activeWordIndex: resolved });
        }
      },
      onEnd() {
        if (myPageGen !== pageGeneration || myUtterGen !== utteranceGeneration) return;
        activeWindow = null;
        emit({
          status: snapshot.audioUri ? "ready" : "idle-not-generated",
          activeWordIndex: null,
        });
      },
      onError() {
        if (myPageGen !== pageGeneration || myUtterGen !== utteranceGeneration) return;
        activeWindow = null;
        emit({
          status: "error-speech-unavailable",
          activeWordIndex: null,
          errorMessage: "Device voice narration failed while speaking.",
        });
      },
    };

    emit({
      status: "speaking-device-voice",
      activeWordIndex: initialWord,
      errorMessage: null,
    });
    try {
      deps.speech.speak(handle);
    } catch (e: unknown) {
      if (myPageGen !== pageGeneration || myUtterGen !== utteranceGeneration) return;
      activeWindow = null;
      const msg = e instanceof Error ? e.message : String(e);
      emit({
        status: "error-speech-unavailable",
        activeWordIndex: null,
        errorMessage: `Device voice narration could not start: ${msg}`,
      });
    }
  }

  function stopAll(): void {
    stopSpeechInternal();
    stopRecordedInternal();
    emit({
      status: snapshot.audioUri
        ? "ready"
        : snapshot.audioFile
          ? snapshot.status
          : "idle-not-generated",
      activeWordIndex: null,
    });
  }

  function getSnapshot(): NarrationSnapshot {
    return snapshot;
  }

  return {
    loadPage,
    playRecorded,
    pauseRecorded,
    speakFromWord,
    stopAll,
    getSnapshot,
  };
}
