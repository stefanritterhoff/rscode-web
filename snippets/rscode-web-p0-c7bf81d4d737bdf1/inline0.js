
const sink = () => (typeof globalThis.__rscodeTabSink === "function" ? globalThis.__rscodeTabSink : null);
export function rscodeTabs(files, open, active) {
  const target = sink();
  if (target) target({ files: files.slice(), open: open.slice(), active });
}
