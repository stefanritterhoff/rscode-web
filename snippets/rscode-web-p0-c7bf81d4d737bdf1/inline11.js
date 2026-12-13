
const sink = () => (typeof globalThis.__rscodeMinimapSink === "function" ? globalThis.__rscodeMinimapSink : null);
export function rscodeMinimap(state) {
  const target = sink();
  if (target) target(JSON.parse(state));
}
