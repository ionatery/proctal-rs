/** Mock documents, history, devices and permissions (used by the mock backend outside Tauri). */
import type { AudioDevice } from '../bindings/AudioDevice';
import type { ContextDocument } from '../bindings/ContextDocument';
import type { HistoryEntry } from '../bindings/HistoryEntry';
import type { Permission } from '../bindings/Permission';
import type { PermissionStatus } from '../bindings/PermissionStatus';
import type { Speaker } from '../bindings/Speaker';
import { MOCK_ANSWER, MOCK_FEEDBACK, MOCK_PRACTICE_ANSWER, MOCK_PRACTICE_QUESTIONS, MOCK_QUESTION } from './script';

export async function listDevices(speaker: Speaker): Promise<AudioDevice[]> {
  return speaker === 'Interviewer'
    ? [
        { id: 'out-1', name: 'Speakers (Realtek Audio)', is_default: true },
        { id: 'out-2', name: 'Headphones (USB)', is_default: false },
      ]
    : [
        { id: 'in-1', name: 'Microphone Array (Realtek Audio)', is_default: true },
        { id: 'in-2', name: 'Headset Microphone (USB)', is_default: false },
      ];
}

const DAY = 86_400_000;

let docs: ContextDocument[] = [
  { id: 'doc-1', title: 'Resume.pdf', kind: 'Resume', text: 'Alex Rivera\nSenior software engineer. Seven years building data pipelines in Python and Rust.', imported_at: Date.now() - DAY * 3 },
  { id: 'doc-2', title: 'Backend engineer at Northwind', kind: 'JobDescription', text: 'We are hiring a backend engineer to own our ingestion services. You will design APIs, mentor peers and improve reliability.', imported_at: Date.now() - DAY },
];
export async function listDocuments(): Promise<ContextDocument[]> {
  return structuredClone(docs);
}
export async function importDocument(name: string, bytes: Uint8Array): Promise<ContextDocument> {
  const textual = /\.(txt|md)$/i.test(name);
  const text = textual ? new TextDecoder().decode(bytes) : `[Mock extraction of ${name}: ${bytes.byteLength} bytes]`;
  const kind = /resume|cv/i.test(name) ? 'Resume' : /jd|job/i.test(name) ? 'JobDescription' : 'Notes';
  const doc: ContextDocument = { id: crypto.randomUUID(), title: name, kind, text, imported_at: Date.now() };
  docs = [...docs, doc];
  return structuredClone(doc);
}
export async function pickDocuments(): Promise<ContextDocument[]> {
  return [];
}
export async function saveDocument(doc: ContextDocument): Promise<ContextDocument> {
  const exists = doc.id !== '' && docs.some((d) => d.id === doc.id);
  const saved = exists ? { ...doc } : { ...doc, id: crypto.randomUUID(), imported_at: Date.now() };
  docs = exists ? docs.map((d) => (d.id === doc.id ? saved : d)) : [...docs, saved];
  return structuredClone(saved);
}
export async function deleteDocument(id: string): Promise<void> {
  docs = docs.filter((d) => d.id !== id);
}

let history: HistoryEntry[] = [
  { id: 'h1', at_ms: Date.now() - 3_600_000, kind: 'Practice', question: MOCK_PRACTICE_QUESTIONS[0].text, answer: MOCK_PRACTICE_ANSWER, feedback: { ...MOCK_FEEDBACK, question_index: 0 } },
  { id: 'h2', at_ms: Date.now() - 5_000_000, kind: 'Answer', question: MOCK_QUESTION, answer: MOCK_ANSWER, feedback: null },
  { id: 'h3', at_ms: Date.now() - DAY - 600_000, kind: 'Practice', question: MOCK_PRACTICE_QUESTIONS[1].text, answer: MOCK_PRACTICE_ANSWER, feedback: { ...MOCK_FEEDBACK, question_index: 1 } },
  { id: 'h4', at_ms: Date.now() - DAY * 5, kind: 'Answer', question: 'What is the difference between a process and a thread?', answer: 'A process owns its own address space; threads share the process address space.', feedback: null },
];
export function addHistory(e: Omit<HistoryEntry, 'id' | 'at_ms'>) {
  history = [{ ...e, id: crypto.randomUUID(), at_ms: Date.now() }, ...history];
}
export async function listHistory(query: string | null): Promise<HistoryEntry[]> {
  const q = (query ?? '').trim().toLowerCase();
  const hit = (e: HistoryEntry) => `${e.question}\n${e.answer}\n${e.feedback?.model_answer ?? ''}`.toLowerCase().includes(q);
  return structuredClone(history.filter(hit).sort((a, b) => b.at_ms - a.at_ms));
}
export async function deleteHistory(id: string): Promise<void> {
  history = history.filter((e) => e.id !== id);
}
export async function clearHistory(): Promise<void> {
  history = [];
}

const perms = new Map<Permission, PermissionStatus>();
export async function permissionStatus(p: Permission): Promise<PermissionStatus> {
  return perms.get(p) ?? 'NotDetermined';
}
export async function requestPermission(p: Permission): Promise<PermissionStatus> {
  await new Promise((r) => setTimeout(r, 250));
  perms.set(p, 'Granted');
  return 'Granted';
}
