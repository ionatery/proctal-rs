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
import { chunk, MOCK_ANSWER, MOCK_CAPTIONS, MOCK_QUESTION } from './script';

type Unsubscribe = () => void;

export const CHUNK_INTERVAL_MS = 30;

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
    emit({ kind: 'Answer', data: { kind: 'Done', answer_id: id, usage: { input_tokens: 412, output_tokens: 188 }, tier: 'fast' } });
    setPhase(levelTimer ? { kind: 'Listening' } : { kind: 'Idle' });
  }, CHUNK_INTERVAL_MS);
}

function cancelAnswer() {
  if (answerTimer) clearInterval(answerTimer);
  answerTimer = null;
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
    case 'AnswerImages':
      streamAnswer('What does the attached image show?');
      break;
    case 'Cancel':
      if (answerTimer) {
        cancelAnswer();
        emit({ kind: 'Error', data: { kind: 'Cancelled' } });
        setPhase(levelTimer ? { kind: 'Listening' } : { kind: 'Idle' });
      }
      break;
    case 'CopyAnswer':
      emit({ kind: 'Clipboard', data: lastAnswer });
      break;
    case 'ClearImages':
      emit({ kind: 'Images', data: [] });
      break;
    case 'StartPractice':
      setPhase({ kind: 'Practice', step: 'Asking' });
      emit({ kind: 'Practice', data: { kind: 'Question', index: 0, total: action.count ?? 3, text: MOCK_QUESTION, category: 'Coding' } });
      break;
    case 'EndPractice':
      emit({ kind: 'Practice', data: { kind: 'Finished' } });
      setPhase({ kind: 'Idle' });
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
  save_history: true,
  auto_answer: false,
  show_captions: true,
  hotkeys: { show_hide: 'CmdOrCtrl+Shift+Space', listen: null, answer: null, capture: null, practice: null },
};
const secrets = new Map<string, string>();

export async function getPrefs(): Promise<AppPreferences> {
  return structuredClone(prefs);
}
export async function setPrefs(p: AppPreferences): Promise<void> {
  prefs = structuredClone(p);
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
export async function captureScreen(): Promise<void> {
  const svg = "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='160' height='100'><rect width='160' height='100' fill='%23666'/></svg>";
  emit({ kind: 'Images', data: [{ id: crypto.randomUUID(), data_url: svg, width: 160, height: 100 }] });
}
