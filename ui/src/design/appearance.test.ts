import { expect, it } from 'vitest';
import { applyScale, clampAnswerPx, clampCaptionPx, clampScalePct } from './appearance';

it('clamps the three text-size values to their ranges', () => {
  expect([clampAnswerPx(1), clampAnswerPx(99), clampAnswerPx(17.4)]).toEqual([13, 24, 17]);
  expect([clampCaptionPx(1), clampCaptionPx(99), clampCaptionPx(14)]).toEqual([11, 18, 14]);
  expect([clampScalePct(10), clampScalePct(500), clampScalePct(110)]).toEqual([90, 130, 110]);
  expect(clampScalePct(NaN)).toBe(100);
});

it('applyScale sets --ui-scale on the root as a clamped factor', () => {
  expect(applyScale(125)).toBe(125);
  expect(document.documentElement.style.getPropertyValue('--ui-scale')).toBe('1.25');
  expect(applyScale(50)).toBe(90);
  expect(document.documentElement.style.getPropertyValue('--ui-scale')).toBe('0.9');
  applyScale(100);
});
