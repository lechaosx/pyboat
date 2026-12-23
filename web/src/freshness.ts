/**
 * Reloads the page if a newer version has been published. GitHub Pages lets
 * browsers reuse the page for ten minutes without asking, and a tab can stay
 * open for days. `script` is the entry script this page runs; its name changes
 * with everything it imports. `mayReload` is asked when the answer is there.
 */
export async function reloadIfOutdated(script: string, mayReload: () => boolean): Promise<void> {
  try {
    const response = await fetch(location.href, { cache: "no-cache", signal: AbortSignal.timeout(10_000) });
    if (!response.ok || (await response.text()).includes(script.split("/").pop()!) || !mayReload()) return;
    // Servers of the delivery network can disagree after a deploy and answer
    // with either version, so each script reloads a tab only once.
    const reloaded = `reloaded ${script}`;
    if (sessionStorage.getItem(reloaded) !== null) return;
    sessionStorage.setItem(reloaded, "");
    location.reload();
  } catch { /* Without network or storage the page stays as it is. */ }
}
