import { differences, median, quantile } from "./frames";
import { ms, type Report } from "./report";

const pause = (ms: number): Promise<void> => new Promise(done => setTimeout(done, ms));

export interface Connection { roundTripMs: number; unevenMs: number }

/**
 * Watches the match for a few seconds over a connection like the engine's own.
 * Without the key of a boat and a request to join, the server has none to give.
 */
export async function measureConnection(report: Report, [address, options]: ConstructorParameters<typeof WebTransport>, seconds: number): Promise<Connection | undefined> {
  const url = new URL(address);
  url.search = "";
  report.section("Connection");
  const fromMs = performance.now(), transport = new WebTransport(url, options);
  let ended = "";
  transport.closed.then(() => { ended = "closed"; }, (error: unknown) => { ended = String(error); });
  try {
    await Promise.race([transport.ready, pause(10_000).then(() => { throw new Error("no answer in 10 seconds"); })]);
  } catch (error) {
    transport.close();
    report.more(`the server can't be reached: ${error}`);
    return;
  }
  const openedMs = performance.now() - fromMs;

  // A state of the match can come in several datagrams right after each other.
  const cameMs: number[] = [];
  let datagrams = 0, bytes = 0, latestMs = -Infinity;
  const reader = transport.datagrams?.readable.getReader() as ReadableStreamDefaultReader<Uint8Array> | undefined;
  const reading = (async () => {
    for (let next; reader && !(next = await reader.read()).done;) {
      const nowMs = performance.now();
      datagrams += 1;
      bytes += next.value.length;
      if (nowMs - latestMs > 5) cameMs.push(nowMs);
      latestMs = nowMs;
    }
  })().catch(() => {});

  // The browser says a stream is closed once the server has confirmed its end,
  // so an empty one is there and back.
  const roundTripsMs: number[] = [];
  const untilMs = performance.now() + seconds * 1000;
  while (performance.now() < untilMs && !ended) {
    const sentMs = performance.now();
    try {
      const stream = await transport.createUnidirectionalStream();
      const closed = await Promise.race([stream.close().then(() => true), pause(2000)]);
      if (closed) roundTripsMs.push(performance.now() - sentMs);
    } catch { break; }
    await pause(250);
  }
  const stats = await (transport as unknown as { getStats?(): Promise<Record<string, unknown>> }).getStats?.().catch(() => undefined);
  const early = ended;
  if (!early) transport.close();
  await Promise.race([reading, pause(500)]);

  const gapsMs = differences(cameMs), watched = cameMs.length > 10;
  report.more(
    `opened in ${ms(openedMs)}, watched for ${seconds} s${early && `; it ended early: ${early}`}`,
    `round trip: ${roundTripsMs.length ? `median ${ms(median(roundTripsMs))}, best ${ms(Math.min(...roundTripsMs))}, worst ${ms(Math.max(...roundTripsMs))}, ${roundTripsMs.length} times; the server may wait up to 25 ms before it confirms` : "not told"}`,
    stats && `the browser's own numbers: ${JSON.stringify(stats)}`,
    !reader && "this browser has no datagrams, so what the server sends was not watched",
    reader && `came: ${datagrams} datagrams at ${cameMs.length} times, ${(bytes * 8 / 1e6 / seconds).toFixed(2)} Mbit/s`,
    watched && `between those times: median ${ms(median(gapsMs))}, 95% within ${ms(quantile(gapsMs, .95))}, worst ${ms(Math.max(...gapsMs))}; one that got lost shows as a gap`,
  );
  if (!watched) return;
  return { roundTripMs: roundTripsMs.length ? median(roundTripsMs) : NaN, unevenMs: quantile(gapsMs, .95) - median(gapsMs) };
}
