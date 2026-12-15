
const sink = () => (typeof globalThis.__rscodeScrollSink === "function" ? globalThis.__rscodeScrollSink : null);
export function rscodeScroll(state, text) {
  const target = sink();
  if (target) target({ ...JSON.parse(state), text });
}
