import type { AttachmentThumb } from '../bindings/AttachmentThumb';
import type { CaptionTurn } from '../bindings/CaptionTurn';
import type { PracticeEvent } from '../bindings/PracticeEvent';
import type { PracticeFeedback } from '../bindings/PracticeFeedback';
import type { PracticeQuestion } from '../bindings/PracticeQuestion';
import type { EngineEvent, Levels, SessionPhase, Speaker } from '../ipc';
import { describeError } from '../overlay/errors';

const MAX_CAPTIONS = 8;

/** Render-only engine state shared by the overlay and the main window: folds engine events into what the views show. */
export class EngineStore {
  phase = $state<SessionPhase>({ kind: 'Idle' });
  levels = $state<Levels>({ interviewer: 0, candidate: 0 });
  captions = $state<CaptionTurn[]>([]);
  answerId = $state(0);
  question = $state('');
  answer = $state('');
  streaming = $state(false);
  images = $state<AttachmentThumb[]>([]);
  notice = $state<string | null>(null);
  practiceQuestion = $state<PracticeQuestion | null>(null);
  practiceTimer = $state<number | null>(null);
  /** Largest remaining_s seen for the current question: the ring's full scale. */
  practiceTotal = $state(0);
  feedback = $state<PracticeFeedback | null>(null);
  /** Suggested follow-up questions for the answer (or practice feedback) on screen. */
  suggestions = $state<string[]>([]);
  /** Speakers whose live transcription is reconnecting (cleared by their next caption). */
  reconnecting = $state<Speaker[]>([]);
  /** The practice step, or null outside a practice session. */
  practiceStep = $derived(this.phase.kind === 'Practice' ? this.phase.step : null);

  applyPhase = (p: SessionPhase) => {
    this.phase = p;
  };

  applyLevels = (l: Levels) => {
    this.levels = l;
  };

  apply = (e: EngineEvent) => {
    switch (e.kind) {
      case 'Caption': {
        this.reconnecting = this.reconnecting.filter((s) => s !== e.data.speaker);
        const i = this.captions.findIndex((c) => c.id === e.data.id);
        if (i >= 0) this.captions[i] = e.data;
        // Ids follow item order; a turn that first shows up late (its final came after a newer
        // turn's partial) still belongs above it.
        else this.captions = [...this.captions, e.data].sort((a, b) => a.id - b.id).slice(-MAX_CAPTIONS);
        break;
      }
      case 'Answer': {
        const a = e.data;
        if (a.kind === 'Start') {
          this.answerId = a.answer_id;
          this.question = a.question;
          this.answer = '';
          this.streaming = true;
          this.notice = null;
          this.suggestions = [];
        } else if (a.answer_id === this.answerId) {
          if (a.kind === 'Delta') this.answer += a.text;
          // A Done after Cancel is a normal end: the partial answer stays, no notice.
          else if (a.kind === 'Done') this.streaming = false;
          else {
            this.streaming = false;
            this.notice = a.message;
          }
        }
        break;
      }
      case 'Practice':
        this.applyPractice(e.data);
        break;
      case 'Suggestions':
        // Chips arrive after Done, for one answer: anything for an answer that was replaced meanwhile is dropped.
        if (e.data.answer_id === this.answerId) this.suggestions = e.data.items;
        break;
      case 'Images':
        this.images = e.data;
        break;
      case 'Reconnecting':
        if (!this.reconnecting.includes(e.data.speaker)) this.reconnecting = [...this.reconnecting, e.data.speaker];
        break;
      case 'Error': {
        this.streaming = false;
        this.notice = describeError(e.data);
        break;
      }
    }
  };

  private applyPractice(p: PracticeEvent) {
    if (p.kind === 'Question') {
      this.practiceQuestion = p;
      // A new question starts clean: no earlier answer, error or chips under it.
      this.question = '';
      this.answer = '';
      this.streaming = false;
      this.notice = null;
      this.suggestions = [];
      this.feedback = null;
      this.practiceTimer = null;
      this.practiceTotal = 0;
      this.captions = [];
    } else if (p.kind === 'Timer') {
      this.practiceTimer = p.remaining_s;
      this.practiceTotal = Math.max(this.practiceTotal, p.remaining_s);
    }
    else if (p.kind === 'Feedback') this.feedback = p;
    else {
      this.practiceQuestion = null;
      this.practiceTimer = null;
      this.notice = null;
      this.suggestions = [];
    }
  }

  /** "Clear transcript": the engine drops its buffer, the rail empties with it. */
  clearCaptions = () => {
    this.captions = [];
    this.reconnecting = [];
  };

  dismissNotice = () => {
    this.notice = null;
  };
}
