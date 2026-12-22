// A node --test reporter that repeats each failed test as an annotation, so a failure is readable on the run's page
// without signing in to download the log.
const clean = text => String(text ?? "").replace(/%/g, "%25").replace(/\r/g, "").replace(/\n/g, "%0A").slice(0, 1200);
export default async function* annotate(source) {
  let shown = 0;
  for await (const { type, data } of source) {
    if (type !== "test:fail" || data.details?.error?.failureType === "subtestsFailed" || shown++ >= 10) continue;
    const cause = data.details?.error?.cause;
    yield `::error::${clean(data.name)}%0A${clean(cause?.stack ?? cause ?? data.details?.error)}\n`;
  }
}
