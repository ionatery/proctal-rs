import { remend } from './remend';
import { renderMarkdown } from './render';
import { splitBlocks } from './split';

export interface StreamView {
  /** HTML of closed blocks. Entries never change once pushed (until `reset`). */
  frozen: readonly string[];
  /** HTML of the open tail. */
  tail: string;
}

/**
 * Incremental renderer for append-only text. Closed blocks are rendered once and kept;
 * each update re-renders only the open tail (after `remend`). If the new text is not an
 * append of the previous text, everything is rebuilt.
 */
export class StreamingMarkdown {
  /** Number of markdown-it renders performed so far (tests assert on this). */
  renderCount = 0;
  private text = '';
  private consumed = 0;
  private frozen: string[] = [];
  private tailText = '\u0000';
  private tailHtml = '';
  private tailRemendIdentity = false;

  constructor(private readonly render: (src: string) => string = renderMarkdown) {}

  reset(): void {
    this.text = '';
    this.consumed = 0;
    this.frozen = [];
    this.tailText = '\u0000';
    this.tailHtml = '';
  }

  update(text: string): StreamView {
    if (!text.startsWith(this.text.slice(0, this.consumed)) || text.length < this.consumed) this.reset();
    this.text = text;
    const { closed, consumed, tail } = splitBlocks(text, this.consumed);
    if (closed.length > 0) {
      const next = this.frozen.slice();
      for (const src of closed) {
        // A block that was the whole open tail a moment ago is already rendered.
        if (src === this.tailText && this.tailRemendIdentity) next.push(this.tailHtml);
        else {
          next.push(this.render(src));
          this.renderCount++;
        }
      }
      this.frozen = next;
      this.consumed = consumed;
    }
    if (tail !== this.tailText) {
      this.tailText = tail;
      const fixed = remend(tail);
      this.tailRemendIdentity = fixed === tail;
      this.tailHtml = tail.trim() === '' ? '' : this.render(fixed);
      if (tail.trim() !== '') this.renderCount++;
    }
    return { frozen: this.frozen, tail: this.tailHtml };
  }
}
