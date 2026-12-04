/** Levels arrive as linear RMS (speech ≈ 0.01–0.2). Map −60…0 dBFS onto 0…1 so meters respond to ordinary speech. */
export const toMeter = (rms: number): number => (rms > 0 ? Math.min(1, Math.max(0, (20 * Math.log10(rms) + 60) / 60)) : 0);
