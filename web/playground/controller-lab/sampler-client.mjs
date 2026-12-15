const pending = new Map();
let worker;
let nextId = 0;

function startWorker() {
  const instance = new Worker(new URL("./sampler-worker.mjs", import.meta.url), { type: "module" });

  function fail(message) {
    if (worker !== instance) return;
    instance.terminate();
    worker = undefined;
    for (const { reject } of pending.values()) reject(new Error(message));
    pending.clear();
  }

  instance.onerror = event => fail(event.message || "The sampler worker could not start.");
  instance.onmessageerror = () => fail("Couldn’t read the sampler results.");
  instance.onmessage = ({ data: { id, values, error } }) => {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    if (error) request.reject(new Error(error));
    else request.resolve(values);
  };
  return instance;
}

export function sample(operation, rows, input) {
  return new Promise((resolve, reject) => {
    worker ??= startWorker();
    const id = nextId++;
    pending.set(id, { resolve, reject });
    try {
      worker.postMessage({ id, operation, rows, input });
    } catch (error) {
      pending.delete(id);
      reject(error);
    }
  });
}
