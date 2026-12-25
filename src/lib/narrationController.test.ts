import { describe, expect, it, vi } from "vitest";
import {
  createNarrationController,
  detectAudioFormat,
  type AudioPort,
  type SpeechPort,
  type SpeechUtteranceHandle,
} from "./narrationController";
import { parseStoryBlocks } from "./richtext";
import { collectPageWords } from "./wordNarration";

const SYNTHETIC_SENTENCE = "The tiny lantern glowed by the mossy bridge.";
const SYNTHETIC_WORDS = collectPageWords(parseStoryBlocks(SYNTHETIC_SENTENCE));

function createFakeAudio(): AudioPort & { triggerEnded: () => void; setPlayError: (e: Error | null) => void } {
  let playErr: Error | null = null;
  let onEnded: (() => void) | null = null;
  return {
    src: null,
    currentTime: 0,
    paused: true,
    load: vi.fn(),
    play: vi.fn(async function (this: AudioPort) {
      if (playErr) throw playErr;
      this.paused = false;
    }),
    pause: vi.fn(function (this: AudioPort) {
      this.paused = true;
    }),
    setOnEnded(cb: () => void) {
      onEnded = cb;
    },
    triggerEnded() {
      this.paused = true;
      onEnded?.();
    },
    setPlayError(e: Error | null) {
      playErr = e;
    },
  };
}

function createFakeSpeech(): SpeechPort & { utterances: SpeechUtteranceHandle[]; cancelCount: number } {
  const port = {
    utterances: [] as SpeechUtteranceHandle[],
    cancelCount: 0,
    speak(handle: SpeechUtteranceHandle) {
      port.utterances.push(handle);
    },
    cancel() {
      port.cancelCount += 1;
    },
  };
  return port;
}

describe("narrationController", () => {
  it("detects supported native audio formats honestly without guessing", () => {
    expect(detectAudioFormat("p1.wav")).toBe("wav");
    expect(detectAudioFormat("p1.MP3")).toBe("mp3");
    expect(detectAudioFormat("p1.ogg")).toBe("ogg");
    expect(detectAudioFormat("p1.m4a")).toBe("m4a");
    expect(detectAudioFormat("p1.webm")).toBe("webm");
    expect(detectAudioFormat("p1.exe")).toBeNull();
    expect(detectAudioFormat(null)).toBeNull();
  });

  it("reports honest not-yet-generated, missing-audio, load-failed, playback-failed, and speech-unavailable states", async () => {
    const audio = createFakeAudio();
    const speech = createFakeSpeech();

    // Not yet generated
    const ctrl = createNarrationController({
      audio,
      speech,
      loadAudio: vi.fn(async () => null),
    });
    await ctrl.loadPage({
      pageId: "p1",
      words: SYNTHETIC_WORDS,
      audioFile: null,
      freshness: "none",
    });
    expect(ctrl.getSnapshot().status).toBe("idle-not-generated");
    expect(ctrl.getSnapshot().audioFormat).toBeNull();
    expect(ctrl.getSnapshot().freshness).toBe("none");

    // Missing audio file (audioFile set, loader returns null)
    await ctrl.loadPage({
      pageId: "p2",
      words: SYNTHETIC_WORDS,
      audioFile: "p2-missing.wav",
      freshness: "unverified",
    });
    expect(ctrl.getSnapshot().status).toBe("missing-audio");
    expect(ctrl.getSnapshot().errorMessage).toMatch(/missing/i);
    expect(ctrl.getSnapshot().freshness).toBe("unverified");
    expect(ctrl.getSnapshot().freshnessNotice).toMatch(/unverified/i);

    // Load failed
    const failCtrl = createNarrationController({
      audio,
      speech,
      loadAudio: vi.fn(async () => {
        throw new Error("disk unreadable");
      }),
    });
    await failCtrl.loadPage({
      pageId: "p3",
      words: SYNTHETIC_WORDS,
      audioFile: "p3.ogg",
      freshness: "stale",
    });
    expect(failCtrl.getSnapshot().status).toBe("error-load-failed");
    expect(failCtrl.getSnapshot().errorMessage).toContain("disk unreadable");
    expect(failCtrl.getSnapshot().freshnessNotice).toMatch(/out of date|stale/i);

    // Playback failed
    audio.setPlayError(new Error("Audio device busy"));
    const pbCtrl = createNarrationController({
      audio,
      speech,
      loadAudio: vi.fn(async () => "data:audio/wav;base64,UklGRg=="),
    });
    await pbCtrl.loadPage({
      pageId: "p4",
      words: SYNTHETIC_WORDS,
      audioFile: "p4.wav",
      freshness: "current",
    });
    expect(pbCtrl.getSnapshot().status).toBe("ready");
    await pbCtrl.playRecorded();
    expect(pbCtrl.getSnapshot().status).toBe("error-playback-failed");
    expect(pbCtrl.getSnapshot().errorMessage).toContain("Audio device busy");

    // Speech unavailable
    const noSpeechCtrl = createNarrationController({
      audio,
      speech: null,
      loadAudio: vi.fn(async () => null),
    });
    await noSpeechCtrl.loadPage({
      pageId: "p5",
      words: SYNTHETIC_WORDS,
      audioFile: null,
      freshness: "none",
    });
    noSpeechCtrl.speakFromWord(0);
    expect(noSpeechCtrl.getSnapshot().status).toBe("error-speech-unavailable");
    expect(noSpeechCtrl.getSnapshot().errorMessage).toMatch(/unavailable/i);
  });

  it("tracks word highlight via onboundary, enforces mutual exclusion, and ignores stale utterance errors", async () => {
    const audio = createFakeAudio();
    const speech = createFakeSpeech();
    const ctrl = createNarrationController({
      audio,
      speech,
      loadAudio: vi.fn(async () => "data:audio/wav;base64,UklGRg=="),
    });
    await ctrl.loadPage({
      pageId: "p1",
      words: SYNTHETIC_WORDS,
      audioFile: "p1.wav",
      freshness: "current",
    });

    await ctrl.playRecorded();
    expect(ctrl.getSnapshot().status).toBe("playing-recorded");

    // Tapping a word pauses recorded audio (mutual exclusion) and starts device speech.
    ctrl.speakFromWord(2); // starts at "lantern"
    expect(audio.paused).toBe(true);
    expect(ctrl.getSnapshot().status).toBe("speaking-device-voice");
    expect(ctrl.getSnapshot().activeWordIndex).toBe(2);

    const u1 = speech.utterances[0];
    u1.onBoundary?.(u1.text.indexOf("glowed"));
    expect(ctrl.getSnapshot().activeWordIndex).toBe(3);

    // Tapping a new word cancels u1 and starts u2; late u1.onError MUST NOT clobber u2!
    ctrl.speakFromWord(5); // starts at "the"
    expect(speech.cancelCount).toBe(1);
    const u2 = speech.utterances[1];
    u1.onError?.();
    expect(ctrl.getSnapshot().status).toBe("speaking-device-voice");
    expect(ctrl.getSnapshot().activeWordIndex).toBe(5);

    u2.onBoundary?.(u2.text.indexOf("bridge"));
    expect(ctrl.getSnapshot().activeWordIndex).toBe(7);

    // Starting recorded playback cancels active speech and clears word highlight.
    await ctrl.playRecorded();
    expect(speech.cancelCount).toBe(2);
    expect(ctrl.getSnapshot().activeWordIndex).toBeNull();
    expect(ctrl.getSnapshot().status).toBe("playing-recorded");

    // Pause / resume / stop transitions.
    ctrl.pauseRecorded();
    expect(ctrl.getSnapshot().status).toBe("paused-recorded");
    ctrl.stopAll();
    expect(ctrl.getSnapshot().status).toBe("ready");
    expect(audio.currentTime).toBe(0);
    expect(ctrl.getSnapshot().activeWordIndex).toBeNull();
  });

  it("cancels active playback on navigation and discards late async audio loads from prior page", async () => {
    const audio = createFakeAudio();
    const speech = createFakeSpeech();
    let resolvePage1!: (uri: string | null) => void;
    const loadAudio = vi.fn((_pageId: string) => {
      if (_pageId === "p1") {
        return new Promise<string | null>((r) => {
          resolvePage1 = r;
        });
      }
      return Promise.resolve("data:audio/mp3;base64,SUQz");
    });

    const ctrl = createNarrationController({ audio, speech, loadAudio });
    const p1Load = ctrl.loadPage({
      pageId: "p1",
      words: SYNTHETIC_WORDS,
      audioFile: "p1.wav",
      freshness: "current",
    });

    // Navigate to page 2 before page 1 resolves.
    await ctrl.loadPage({
      pageId: "p2",
      words: SYNTHETIC_WORDS,
      audioFile: "p2.mp3",
      freshness: "current",
    });
    expect(ctrl.getSnapshot().pageId).toBe("p2");
    expect(ctrl.getSnapshot().audioFormat).toBe("mp3");
    expect(ctrl.getSnapshot().audioUri).toBe("data:audio/mp3;base64,SUQz");

    // Late page 1 response must be ignored completely!
    resolvePage1("data:audio/wav;base64,LATE");
    await p1Load;
    expect(ctrl.getSnapshot().pageId).toBe("p2");
    expect(ctrl.getSnapshot().audioUri).toBe("data:audio/mp3;base64,SUQz");

    // Start speaking then navigate to an un-narrated page -> cancels speech and resets state.
    ctrl.speakFromWord(0);
    expect(ctrl.getSnapshot().status).toBe("speaking-device-voice");
    await ctrl.loadPage({
      pageId: "p3",
      words: SYNTHETIC_WORDS,
      audioFile: null,
      freshness: "none",
    });
    expect(speech.cancelCount).toBeGreaterThan(0);
    expect(ctrl.getSnapshot().status).toBe("idle-not-generated");
    expect(ctrl.getSnapshot().activeWordIndex).toBeNull();
  });
});
