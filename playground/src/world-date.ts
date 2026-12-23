import { fixedTicksPerSecond } from "./fixed-clock.ts";

export const worldDaySeconds = 86_400;
export const worldYearDays = 365;
const minutesPerDay = 1_440;

const minimumClockStepsPerUlp = 256;
// Keep floating-point spacing at least 256 times finer than one fixed tick.
const maximumClockExponent = 52
  + Math.floor(Math.log2(1 / fixedTicksPerSecond / minimumClockStepsPerUlp))
  + 1;
export const maximumProceduralTimeSeconds = 2 ** maximumClockExponent - 1;

export function advanceProceduralTimeSeconds(timeSeconds: number, elapsedSeconds: number): number {
  return Math.min(maximumProceduralTimeSeconds, timeSeconds + Math.max(0, elapsedSeconds));
}

// A place's calendar day, 1 to 365, and minutes since its midnight. `offsetDays`
// is how far its clock is ahead of world time.
export function localDate(timeSeconds: number, offsetDays: number): { day: number; minutes: number } {
  const days = timeSeconds / worldDaySeconds + offsetDays;
  return {
    day: (Math.floor(days) % worldYearDays + worldYearDays) % worldYearDays + 1,
    minutes: (days - Math.floor(days)) * minutesPerDay,
  };
}

// The same local day at another time of day, or the same time on another day of
// the year. World time starts at 0, so what would come before it comes one day
// or one year later.
export function atLocalMinutes(timeSeconds: number, offsetDays: number, minutes: number): number {
  const seconds = timeSeconds + (minutes - localDate(timeSeconds, offsetDays).minutes) * 60;
  return boundedTimeSeconds(seconds < 0 ? seconds + worldDaySeconds : seconds);
}

export function atLocalDay(timeSeconds: number, offsetDays: number, day: number): number {
  const seconds = timeSeconds + (day - localDate(timeSeconds, offsetDays).day) * worldDaySeconds;
  return boundedTimeSeconds(seconds < 0 ? seconds + worldYearDays * worldDaySeconds : seconds);
}

function boundedTimeSeconds(seconds: number): number {
  return Math.min(maximumProceduralTimeSeconds, seconds);
}
