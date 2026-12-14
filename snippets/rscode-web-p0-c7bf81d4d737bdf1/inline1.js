
const sink = () => (typeof globalThis.__rscodeBreadcrumbsSink === "function" ? globalThis.__rscodeBreadcrumbsSink : null);
export function rscodeBreadcrumbs(state) {
  const target = sink();
  if (target) target(JSON.parse(state));
}
