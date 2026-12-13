
const workspace = () => globalThis.__rscodeFs ?? null;
export function rscodePresent() { return workspace() ? 1 : 0; }
export function rscodeKind() { const fs = workspace(); return fs ? fs.kind : ""; }
export function rscodeFolder() { const fs = workspace(); return fs ? fs.folder : ""; }
export function rscodeCount() { const fs = workspace(); return fs ? fs.entries.length : 0; }
export function rscodeName(index) { const fs = workspace(); const entry = fs ? fs.entries[index] : null; return entry ? entry.name : ""; }
export function rscodeHas(name) { const fs = workspace(); return fs && fs.entries.some((entry) => entry.name === name) ? 1 : 0; }
export function rscodeText(name) { const fs = workspace(); const entry = fs ? fs.entries.find((candidate) => candidate.name === name) : null; return entry ? entry.text : ""; }
export function rscodeWrite(name, text) { const fs = workspace(); if (fs) { fs.write(name, text); } }
