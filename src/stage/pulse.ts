import type { Levels } from '../shared/types';

const RISE = [0.07, 0.12, 0.1];
const FALL = [0.5, 0.7, 0.45];

/** Turns raw levels into movement that never jerks. */
export class Pulse {
  private readonly target: [number, number, number] = [0, 0, 0];
  readonly value: [number, number, number] = [0, 0, 0];
  /** Slow energy of the music, about four seconds. */
  energy = 0;
  private heard = 0;

  hear(levels: Levels, now: number): void {
    this.target[0] = levels.low;
    this.target[1] = levels.mid;
    this.target[2] = levels.high;
    this.heard = now;
  }

  update(now: number, step: number): void {
    // Without fresh levels the picture comes to rest.
    const silent = now - this.heard > 0.5;
    for (let i = 0; i < 3; i++) {
      const target = silent ? 0 : this.target[i]!;
      const pace = target > this.value[i]! ? RISE[i]! : FALL[i]!;
      this.value[i] = this.value[i]! + (target - this.value[i]!) * (1 - Math.exp(-step / pace));
    }
    const loud = this.value[0] * 0.6 + this.value[1] * 0.4;
    this.energy += (loud - this.energy) * (1 - Math.exp(-step / 4));
  }
}
