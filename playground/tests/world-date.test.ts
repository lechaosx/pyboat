import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  advanceProceduralTimeSeconds,
  atLocalDay,
  atLocalMinutes,
  localDate,
  maximumProceduralTimeSeconds,
  worldDaySeconds,
} from "../src/world-date.ts";

describe("playground world date", () => {
  test("keeps fixed ticks representable at the latest time", () => {
    const tickSeconds = 1 / 60;
    const representedTick = maximumProceduralTimeSeconds + tickSeconds - maximumProceduralTimeSeconds;

    assert.ok(representedTick > 0);
    assert.ok(Math.abs(representedTick - tickSeconds) <= tickSeconds / 256);
  });

  test("clamps continued playback at the precise clock boundary", () => {
    assert.equal(
      advanceProceduralTimeSeconds(maximumProceduralTimeSeconds - 1, 100_000),
      maximumProceduralTimeSeconds,
    );
  });

  test("setting the local time or day keeps the other", () => {
    const offsetDays = 0.25;
    const start = 400 * worldDaySeconds;
    assert.deepEqual(localDate(start, offsetDays), { day: 36, minutes: 360 });
    assert.deepEqual(localDate(atLocalMinutes(start, offsetDays, 1_080), offsetDays), { day: 36, minutes: 1_080 });
    assert.deepEqual(localDate(atLocalDay(start, offsetDays, 365), offsetDays), { day: 365, minutes: 360 });
  });

  test("a clock behind the world's first midnight reads the last day of the year", () => {
    assert.deepEqual(localDate(0, -0.25), { day: 365, minutes: 1_080 });
    assert.deepEqual(localDate(atLocalDay(0, -0.25, 1), -0.25), { day: 1, minutes: 1_080 });
  });

  test("setting a date before the world began gives the next such date", () => {
    assert.deepEqual(localDate(atLocalMinutes(0, 0.5, 360), 0.5), { day: 2, minutes: 360 });
    assert.equal(atLocalDay(0.75 * worldDaySeconds, 0.5, 1), 364.75 * worldDaySeconds);
  });
});
