import type { AttachmentThumb } from '../bindings/AttachmentThumb';
import type { CaptionTurn } from '../bindings/CaptionTurn';
import type { PracticeEvent } from '../bindings/PracticeEvent';
import type { PracticeFeedback } from '../bindings/PracticeFeedback';
import type { PracticeQuestion } from '../bindings/PracticeQuestion';
import type { EngineEvent, Levels, SessionPhase } from '../ipc';
import { describeError } from './errors';

const MAX_CAPTIONS = 8;

/** Render-only state for the overlay: folds engine events into what the view shows. */
export class OverlayStore {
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
  clipboard = $state<string | null>(null);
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
        const i = this.captions.findIndex((c) => c.id === e.data.id);
        if (i >= 0) this.captions[i] = e.data;
        else this.captions = [...this.captions, e.data].slice(-MAX_CAPTIONS);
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
        } else if (a.answer_id === this.answerId) {
          if (a.kind === 'Delta') this.answer += a.text;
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
      case 'Images':
        this.images = e.data;
        break;
      case 'Clipboard':
        this.clipboard = e.data;
        void navigator.clipboard?.writeText(e.data).catch(() => {});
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
    }
  }

  dismissNotice = () => {
    this.notice = null;
  };
}
