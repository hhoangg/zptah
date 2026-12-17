// The scripted replies of the landing demo: what an agent "does" for a message, picked by keywords in what the visitor
// typed, so a reply roughly fits the prompt. Pure data and functions (no DOM, no network); demoWorld.ts plays them.

export interface Phase {
  kind: "research" | "edit" | "run" | "agent" | "think";
  title: string;
  steps: string[];
}
export interface Script {
  phases: Phase[];
  /** The final answer (markdown). `{task}` is the visitor's text, shortened. */
  answer: string;
}

interface Rule {
  test: RegExp;
  script: Script;
}

const RULES: Rule[] = [
  {
    test: /\b(open|create|make)\b.*\b(pr|pull request)\b|^(yes|yep|sure|ok|okay|please|do it|go ahead|ship it|lgtm)\b/i,
    script: {
      phases: [{ kind: "run", title: "Opened a pull request", steps: ["git push -u origin HEAD", "gh pr create --fill"] }],
      answer: "Pushed the branch and opened **PR #215**. CI is running, and I'll tell you if anything goes red.\n\n**PR ready** for review.",
    },
  },
  {
    test: /\b(deploy|release|ship|publish|version|tag|changelog)\b/i,
    script: {
      phases: [
        { kind: "run", title: "Checked main", steps: ["git log --oneline v1.5.0..main", "18 commits"] },
        { kind: "edit", title: "Edited 2 files", steps: ["CHANGELOG.md", "package.json"] },
      ],
      answer: "Prepared **1.6.0**: 18 commits since 1.5.0, grouped into features, fixes and docs in `CHANGELOG.md`, and bumped the version.\n\nI did not tag or publish anything. Want me to open the release PR?",
    },
  },
  {
    test: /\b(flaky|test|tests|spec|coverage|vitest|jest)\b/i,
    script: {
      phases: [
        { kind: "run", title: "Ran the suite 20 times", steps: ["pnpm vitest run --repeat 20", "3 of 20 runs failed"] },
        { kind: "research", title: "Read 2 files", steps: ["test/sync.test.ts", "src/sync/client.ts"] },
        { kind: "edit", title: "Edited 1 file", steps: ["test/sync.test.ts"] },
        { kind: "run", title: "Ran the suite 20 times", steps: ["pnpm vitest run --repeat 20", "20 of 20 passed"] },
      ],
      answer: "The test waited on a real timer, so it raced the retry. I switched it to fake timers and awaited the retry promise.\n\n- **20 of 20** runs pass now (3 of 20 failed before)\n- No production code changed\n\nWant me to open a PR?",
    },
  },
  {
    test: /\b(bug|fix|broken|error|crash|exception|500|fails?)\b/i,
    script: {
      phases: [
        { kind: "research", title: "Searched the code", steps: ['rg "throw new" src/routes', "src/routes/api.ts", "src/lib/errors.ts"] },
        { kind: "edit", title: "Edited 2 files", steps: ["src/routes/api.ts", "test/api.test.ts"] },
        { kind: "run", title: "Ran the tests", steps: ["pnpm vitest run test/api.test.ts", "12 passed"] },
      ],
      answer: "Found it: an empty body made `JSON.parse` throw before validation, so the route answered **500** instead of **400**.\n\n- parse inside the validator and return a `400` with a message\n- added a regression test for the empty body\n\nAll 12 API tests pass. Want me to open a PR?",
    },
  },
  {
    test: /\b(doc|docs|readme|document)\b/i,
    script: {
      phases: [
        { kind: "research", title: "Read 3 files", steps: ["README.md", "docs/api.md", "src/index.ts"] },
        { kind: "edit", title: "Edited 2 files", steps: ["README.md", "docs/api.md"] },
      ],
      answer: "Updated the docs:\n\n- **README.md**: a quick start that works from a clean clone\n- **docs/api.md**: every public function with an example\n\nI checked each example against the code. Want me to open a PR?",
    },
  },
  {
    test: /\b(slow|perf|performance|fast|faster|latency|memory|leak|optimi[sz]e|cache)\b/i,
    script: {
      phases: [
        { kind: "run", title: "Profiled", steps: ["pnpm bench", "p95 412 ms"] },
        { kind: "research", title: "Read 2 files", steps: ["src/db/queries.ts", "src/routes/sessions.ts"] },
        { kind: "edit", title: "Edited 2 files", steps: ["src/db/queries.ts", "src/routes/sessions.ts"] },
        { kind: "run", title: "Profiled again", steps: ["pnpm bench", "p95 96 ms"] },
      ],
      answer: "The sessions list ran one query per row. I batched it into a single query with an index on `updated_at`.\n\n| | before | after |\n| --- | --- | --- |\n| p95 | 412 ms | **96 ms** |\n| queries per request | 51 | **2** |\n\nWant me to open a PR?",
    },
  },
  {
    test: /\b(dark mode|css|ui|button|layout|design|style|theme|page|screen)\b/i,
    script: {
      phases: [
        { kind: "research", title: "Read 3 files", steps: ["src/styles/tokens.css", "src/components/Settings.tsx", "src/components/Button.tsx"] },
        { kind: "edit", title: "Edited 3 files", steps: ["src/styles/tokens.css", "src/components/Settings.tsx", "src/components/Button.tsx"] },
        { kind: "run", title: "Checked the UI", steps: ["pnpm build", "pnpm test:visual", "4 screenshots updated"] },
      ],
      answer: "Done. The change uses the existing colour tokens, so light and dark both follow the system setting.\n\n- contrast checked: every text pair is at least **4.5:1**\n- 4 visual snapshots updated\n\nWant me to open a PR with the before and after screenshots?",
    },
  },
  {
    test: /\b(refactor|clean ?up|rename|split|extract|simplify|types?|typescript)\b/i,
    script: {
      phases: [
        { kind: "research", title: "Read 5 files", steps: ["src/config/index.ts", "src/config/env.ts", "src/config/defaults.ts", "src/server.ts", "src/cli.ts"] },
        { kind: "edit", title: "Edited 4 files", steps: ["src/config/index.ts", "src/config/schema.ts", "src/server.ts", "src/cli.ts"] },
        { kind: "run", title: "Type-checked and tested", steps: ["pnpm tsc --noEmit", "pnpm vitest run", "214 passed"] },
      ],
      answer: "Refactored the config loader into one validated schema. Behaviour is unchanged: **214 tests pass** and the type check is clean.\n\n- 3 files merged into `src/config/schema.ts`\n- -120 lines overall\n\nWant me to open a PR?",
    },
  },
];

const DEFAULT: Script = {
  phases: [
    { kind: "research", title: "Read 4 files", steps: ["README.md", "src/index.ts", "src/routes/api.ts", "test/api.test.ts"] },
    { kind: "edit", title: "Edited 2 files", steps: ["src/routes/api.ts", "test/api.test.ts"] },
    { kind: "run", title: "Ran the tests", steps: ["pnpm vitest run", "38 passed"] },
  ],
  answer: "Done: **{task}**.\n\n- changed `src/routes/api.ts` and added two tests\n- `pnpm vitest run`: 38 passed\n\nThis ran in its own worktree, so your other sessions were not touched. Want me to open a PR?",
};

/** The script for `text`: the first rule whose keywords match, else the general one. */
export function scriptFor(text: string): Script {
  const rule = RULES.find((r) => r.test.test(text));
  const script = rule?.script ?? DEFAULT;
  const task = shorten(text);
  return { phases: script.phases, answer: script.answer.replaceAll("{task}", task) };
}

/** `text` on one line, at most 80 characters. */
export function shorten(text: string): string {
  const one = text.trim().replace(/\s+/g, " ");
  return (one.length > 80 ? one.slice(0, 79) + "…" : one) || "the task";
}

/** A request as a task title: "Can you fix the flaky test?" -> "Fix the flaky test". */
export function taskTitle(text: string): string {
  let t = shorten(text)
    .replace(/^(hey|hi|hello)[,!.]?\s+/i, "")
    .replace(/^(can|could|would|will) you( please)?\s+/i, "")
    .replace(/^please\s+/i, "")
    .replace(/^(i need you to|i want you to|go and)\s+/i, "")
    .replace(/[?!.\s]+$/, "")
    .replace(/,?\s*please$/i, "");
  t = t.charAt(0).toUpperCase() + t.slice(1);
  return t.slice(0, 60) || "New task";
}

/** A Mono's answer when asked for something: it delegates, then reports back. */
export function monoScripts(text: string): { ack: string; report: string } {
  const task = taskTitle(text);
  const script = scriptFor(text);
  const pr = /PR ready|open a PR|open the release PR/.test(script.answer);
  return {
    ack: `On it. I started a session to **${task.charAt(0).toLowerCase() + task.slice(1)}**, with the goal “checks green, ready for review”. I'll check on it, and ping your phone if it needs a decision.`,
    report: `Update: “${task}” is done and the checks pass.${pr ? " **PR ready** for your review." : ""}`,
  };
}

export const APPROVED: Script = {
  phases: [{ kind: "run", title: "Ran the tests", steps: ["pnpm test --filter webhooks", "14 passed"] }],
  answer: "Thanks! **14 tests pass.** Failed webhooks now retry 5 times with exponential backoff and jitter, then land in the dead-letter queue.\n\nThe branch `eng-482-webhook-retries` is pushed. **PR ready** for review.",
};

export const DENIED: Script = {
  phases: [{ kind: "think", title: "Changed plan", steps: [] }],
  answer: "OK, I won't run the full webhook suite. I ran the type check instead, and it's clean.\n\nTell me when it's fine to run the tests, or send a narrower command.",
};
