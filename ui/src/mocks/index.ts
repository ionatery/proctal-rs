/**
 * Mock backend used outside Tauri. Mirrors the engine's observable behaviour closely
 * enough to develop the UI in a browser: phase changes, 20 Hz levels while listening,
 * scripted captions, and an answer stream delivered in small chunks every ~30 ms.
 */
import type { AppPreferences } from '../bindings/AppPreferences';
import type { EngineEvent } from '../bindings/EngineEvent';
import type { Levels } from '../bindings/Levels';
import type { SessionPhase } from '../bindings/SessionPhase';
import type { UserAction } from '../bindings/UserAction';
import { announceTextPrefs, clampAnswerPx, clampCaptionPx, clampScalePct } from '../design/appearance';
import { addHistory as pushHistory } from './data';
import { chunk, MOCK_ANSWER, MOCK_SUGGESTIONS, MOCK_CAPTIONS, MOCK_FEEDBACK, MOCK_PRACTICE_ANSWER, MOCK_PRACTICE_QUESTIONS, MOCK_QUESTION } from './script';

export * from './data';

type Unsubscribe = () => void;

const CHUNK_INTERVAL_MS = 30;

const eventSubs = new Set<(e: EngineEvent) => void>();
const phaseSubs = new Set<(p: SessionPhase) => void>();
const levelSubs = new Set<(l: Levels) => void>();

let current: SessionPhase = { kind: 'Idle' };
let answerId = 0;
let answerTimer: ReturnType<typeof setInterval> | null = null;
let levelTimer: ReturnType<typeof setInterval> | null = null;
let captionTimers: ReturnType<typeof setTimeout>[] = [];
let lastAnswer = '';

const emit = (e: EngineEvent) => eventSubs.forEach((cb) => cb(e));
function setPhase(p: SessionPhase) {
  current = p;
  phaseSubs.forEach((cb) => cb(p));
}

export function subscribeEvents(cb: (e: EngineEvent) => void): Unsubscribe {
  eventSubs.add(cb);
  return () => eventSubs.delete(cb);
}
export function subscribePhase(cb: (p: SessionPhase) => void): Unsubscribe {
  phaseSubs.add(cb);
  cb(current);
  return () => phaseSubs.delete(cb);
}
export function subscribeLevels(cb: (l: Levels) => void): Unsubscribe {
  levelSubs.add(cb);
  return () => levelSubs.delete(cb);
}

function stopListening() {
  if (levelTimer) clearInterval(levelTimer);
  levelTimer = null;
  captionTimers.forEach(clearTimeout);
  captionTimers = [];
  levelSubs.forEach((cb) => cb({ interviewer: 0, candidate: 0 }));
}

function startListening() {
  setPhase({ kind: 'Connecting' });
  setTimeout(() => {
    if (current.kind !== 'Connecting') return;
    setPhase({ kind: 'Listening' });
    let t = 0;
    levelTimer = setInterval(() => {
      t += 0.05;
      const l = { interviewer: Math.abs(Math.sin(t * 3)) * 0.8, candidate: Math.abs(Math.sin(t * 1.3)) * 0.3 };
      levelSubs.forEach((cb) => cb(l));
    }, 50);
    MOCK_CAPTIONS.forEach((c, i) => {
      const id = i + 1;
      const startedAt = Date.now();
      const words = c.text.split(' ');
      captionTimers.push(
        setTimeout(() => {
          // A partial that grows, then the final: same id, as the contract says.
          for (let w = 1; w <= words.length; w++) {
            captionTimers.push(
              setTimeout(() => emit({ kind: 'Caption', data: { id, speaker: c.speaker, text: words.slice(0, w).join(' '), is_final: w === words.length, started_at_ms: startedAt } }), w * 90),
            );
          }
        }, 600 + i * 2200),
      );
    });
  }, 250);
}

function streamAnswer(question: string) {
  cancelAnswer();
  const id = ++answerId;
  lastAnswer = MOCK_ANSWER;
  const parts = chunk(MOCK_ANSWER);
  let i = 0;
  setPhase({ kind: 'Answering' });
  emit({ kind: 'Answer', data: { kind: 'Start', answer_id: id, question } });
  answerTimer = setInterval(() => {
    if (i < parts.length) {
      emit({ kind: 'Answer', data: { kind: 'Delta', answer_id: id, text: parts[i++]! } });
      return;
    }
    cancelAnswer();
    addHistory({ kind: 'Answer', question, answer: MOCK_ANSWER, feedback: null });
    emit({ kind: 'Answer', data: { kind: 'Done', answer_id: id, usage: { input_tokens: 412, output_tokens: 188 }, tier: 'fast' } });
    if (prefs.suggest_follow_ups) emit({ kind: 'Suggestions', data: { answer_id: id, items: MOCK_SUGGESTIONS } });
    setPhase(levelTimer ? { kind: 'Listening' } : { kind: 'Idle' });
  }, CHUNK_INTERVAL_MS);
}

function cancelAnswer() {
  if (answerTimer) clearInterval(answerTimer);
  answerTimer = null;
}

// ---- Practice ----
type Practice = { total: number; index: number; remaining: number; timers: ReturnType<typeof setTimeout>[]; answer: string };
let practice: Practice | null = null;
const PRACTICE_SECONDS = 90;

function clearPracticeTimers() {
  practice?.timers.forEach((t) => (clearTimeout(t), clearInterval(t)));
  if (practice) practice.timers = [];
}

function askQuestion() {
  const p = practice!;
  clearPracticeTimers();
  p.answer = '';
  const q = MOCK_PRACTICE_QUESTIONS[p.index % MOCK_PRACTICE_QUESTIONS.length]!;
  setPhase({ kind: 'Practice', step: 'Asking' });
  emit({ kind: 'Practice', data: { kind: 'Question', index: p.index + 1, total: p.total, text: q.text, category: q.category, follow_up_of: null } });
  const idx = p.index;
  p.timers.push(
    setTimeout(() => {
      if (practice !== p || p.index !== idx) return;
      setPhase({ kind: 'Practice', step: 'Answering' });
      p.remaining = PRACTICE_SECONDS;
      emit({ kind: 'Practice', data: { kind: 'Timer', remaining_s: p.remaining } });
      p.timers.push(
        setInterval(() => {
          p.remaining = Math.max(0, p.remaining - 1);
          emit({ kind: 'Practice', data: { kind: 'Timer', remaining_s: p.remaining } });
          if (p.remaining === 0) submitPractice();
        }, 1000),
      );
      // Live captions of the candidate's answer: a partial that grows, then the final.
      const words = MOCK_PRACTICE_ANSWER.split(' ');
      for (let w = 1; w <= words.length; w++) {
        p.timers.push(
          setTimeout(() => {
            p.answer = words.slice(0, w).join(' ');
            emit({ kind: 'Caption', data: { id: 100 + idx, speaker: 'Candidate', text: p.answer, is_final: w === words.length, started_at_ms: Date.now() } });
          }, 500 + w * 350),
        );
      }
    }, 700),
  );
}

function submitPractice() {
  const p = practice;
  if (!p || current.kind !== 'Practice' || current.step !== 'Answering') return;
  clearPracticeTimers();
  setPhase({ kind: 'Practice', step: 'Scoring' });
  const idx = p.index;
  p.timers.push(
    setTimeout(() => {
      if (practice !== p) return;
      const feedback = { ...MOCK_FEEDBACK, question_index: idx };
      emit({ kind: 'Practice', data: { kind: 'Feedback', ...feedback } });
      setPhase({ kind: 'Practice', step: 'Feedback' });
      addHistory({ kind: 'Practice', question: MOCK_PRACTICE_QUESTIONS[idx % MOCK_PRACTICE_QUESTIONS.length]!.text, answer: p.answer || MOCK_PRACTICE_ANSWER, feedback });
    }, 1000),
  );
}

function endPractice() {
  clearPracticeTimers();
  practice = null;
  emit({ kind: 'Practice', data: { kind: 'Finished' } });
  setPhase(levelTimer ? { kind: 'Listening' } : { kind: 'Idle' });
}

export async function perform(action: UserAction): Promise<void> {
  switch (action.kind) {
    case 'ToggleListening':
      if (current.kind === 'Listening' || current.kind === 'Connecting') {
        stopListening();
        setPhase({ kind: 'Idle' });
      } else startListening();
      break;
    case 'Answer':
      streamAnswer(action.typed?.trim() || MOCK_QUESTION);
      break;
    case 'FollowUp':
      streamAnswer(action.text.trim());
      break;
    case 'AnswerImages':
      streamAnswer('What does the attached image show?');
      break;
    case 'Cancel':
      if (answerTimer) {
        cancelAnswer();
        // Like the engine: a cancelled answer ends with `Done`, keeping the partial text.
        emit({ kind: 'Answer', data: { kind: 'Done', answer_id: answerId, usage: null, tier: null } });
        setPhase(levelTimer ? { kind: 'Listening' } : { kind: 'Idle' });
      }
      break;
    case 'CopyAnswer':
      emit({ kind: 'Clipboard', data: lastAnswer });
      break;
    case 'ClearImages':
      images = [];
      emit({ kind: 'Images', data: images });
      break;
    case 'RemoveImage':
      images = images.filter((i) => i.id !== action.id);
      emit({ kind: 'Images', data: images });
      break;
    case 'StartPractice':
      practice = { total: Math.min(10, Math.max(1, action.count ?? 3)), index: 0, remaining: 0, timers: [], answer: '' };
      askQuestion();
      break;
    case 'SubmitPracticeAnswer':
      submitPractice();
      break;
    case 'NextQuestion':
      if (practice && current.kind === 'Practice' && current.step === 'Feedback') {
        practice.index++;
        if (practice.index < practice.total) askQuestion();
        else endPractice();
      }
      break;
    case 'EndPractice':
      endPractice();
      break;
    default:
      break;
  }
}

let prefs: AppPreferences = {
  schema_version: 1,
  provider: 'Azure',
  endpoint: '',
  answer_model: '',
  deep_model: '',
  transcribe_model: '',
  transcribe_shared: true,
  transcribe_provider: 'Azure',
  transcribe_endpoint: '',
  language: 'en',
  reasoning: 'Low',
  response_structure: 'Structured',
  custom_instructions: '',
  coding_language: 'python',
  mic_enabled: true,
  output_device: null,
  input_device: null,
  answer_font_px: 17,
  caption_font_px: 13,
  ui_scale_pct: 100,
  save_history: true,
  auto_answer: false,
  show_captions: true,
  overlay_opacity: 0.85,
  overlay_bounds: null,
  suggest_follow_ups: true,
  practice_follow_ups: true,
  spoken_math: true,
  hotkeys: { show_hide: 'F8', listen: 'F9', answer: 'F10', capture: 'F11', practice: null, adjust_overlay: 'F7', navigate_overlay: 'F6', focus_overlay: 'F4', answer_images: 'F3' },
  screen_share_privacy: false,
};
const secrets = new Map<string, string>();

export async function getPrefs(): Promise<AppPreferences> {
  return structuredClone(prefs);
}
export async function setPrefs(p: AppPreferences): Promise<void> {
  prefs = structuredClone(p);
  prefs.answer_font_px = clampAnswerPx(prefs.answer_font_px);
  prefs.caption_font_px = clampCaptionPx(prefs.caption_font_px);
  prefs.ui_scale_pct = clampScalePct(prefs.ui_scale_pct);
  announceTextPrefs(prefs);
}
export async function setAnswerFont(px: number): Promise<void> {
  prefs = { ...prefs, answer_font_px: clampAnswerPx(px) };
  announceTextPrefs(prefs);
}
export async function quitApp(): Promise<void> {
  console.info('[mock] quit_app');
}
export async function openLink(url: string): Promise<void> {
  console.info('[mock] open_link', url);
}
export async function secretSet(account: string, value: string | null): Promise<void> {
  if (value === null || value === '') secrets.delete(account);
  else secrets.set(account, value);
}
export async function secretHas(account: string): Promise<boolean> {
  return secrets.has(account);
}
export async function testConnection(p: AppPreferences, target: 'answer' | 'transcription' = 'answer'): Promise<number> {
  await new Promise((r) => setTimeout(r, 400));
  if (target === 'transcription') {
    const own = !p.transcribe_shared;
    const ep = own ? p.transcribe_endpoint : p.endpoint;
    if (!ep.trim() || !p.transcribe_model.trim() || !secrets.has(own ? 'transcribe-api-key' : 'api-key')) {
      throw new Error('Proctal is not connected yet. Add your endpoint, model and key.');
    }
    return 650;
  }
  if (!p.endpoint.trim() || !p.answer_model.trim() || !secrets.has('api-key')) {
    throw new Error('Proctal is not connected yet. Add your endpoint, model and key.');
  }
  return 420;
}
let images: Extract<EngineEvent, { kind: 'Images' }>['data'] = [];
export async function addImage(bytes: Uint8Array): Promise<void> {
  const url = URL.createObjectURL(new Blob([bytes as BlobPart]));
  images = [...images, { id: crypto.randomUUID(), data_url: url, width: 160, height: 100 }];
  emit({ kind: 'Images', data: images });
}
export async function getImageBytes(_id: string): Promise<Uint8Array | null> {
  return null;
}
export async function reorderImages(ids: string[]): Promise<void> {
  images = ids.map((id) => images.find((i) => i.id === id)).filter((i): i is (typeof images)[number] => !!i);
  emit({ kind: 'Images', data: images });
}
export async function setOverlayOpacity(value: number, save: boolean): Promise<void> {
  if (save) prefs = { ...prefs, overlay_opacity: value };
  window.dispatchEvent(new CustomEvent('proctal:opacity', { detail: value }));
}
export async function captureScreen(): Promise<void> {
  const svg = "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='160' height='100'><rect width='160' height='100' fill='%23666'/></svg>";
  images = [...images, { id: crypto.randomUUID(), data_url: svg, width: 160, height: 100 }];
  emit({ kind: 'Images', data: images });
}

function addHistory(e: Parameters<typeof pushHistory>[0]) {
  if (prefs.save_history) pushHistory(e);
}
