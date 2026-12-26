/** Beyond this the deck really jumped, so the clock jumps too. */
const JUMP = 0.35;
/** Seconds in which most of a small correction is made. */
const GLIDE = 0.45;

/**
 * Position in a track between two reports. Small corrections are spread out,
 * so that the light on the words never stutters.
 */
export class Clock {
  private position = 0;
  private rate = 1;
  private at = 0;
  private error = 0;
  private errorAt = 0;
  private started = false;

  /** All moments are seconds of the same monotonic clock. */
  sync(position: number, rate: number, at: number, now: number): void {
    const before = this.started ? this.read(now) : position;
    this.position = position;
    this.rate = rate;
    this.at = at;
    const error = before - (position + (now - at) * rate);
    this.error = this.started && Math.abs(error) < JUMP ? error : 0;
    this.errorAt = now;
    this.started = true;
  }

  read(now: number): number {
    const left = this.error * Math.exp(-(now - this.errorAt) / GLIDE);
    return this.position + (now - this.at) * this.rate + left;
  }
}
