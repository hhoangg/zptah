// Data hooks of the Changes and Git screens: the 10 s polled queries and the action runner.
import { useCallback, useEffect, useRef } from "react";
import { makeCommandId, useLinkQuery } from "@/data";
import { useLinkConnection, useLinkState } from "@/link";
import { useCapability } from "@/version/capabilities";
import { POLL_MS } from "./gitModel";

export function useChangesQuery(projectId: string) {
  return useLinkQuery("project.changes", { projectId }, { refetchInterval: POLL_MS });
}

export function useGitQuery(projectId: string) {
  return useLinkQuery("project.git", { projectId }, { refetchInterval: POLL_MS });
}

export function useReadOnlyDevice(): boolean {
  return useLinkState((state) => state.permission === "read");
}

/** Remote push in Git, as the desktop advertises it, and only for devices that may write. */
export function useCanPush(): boolean {
  const advertised = useCapability("gitPush");
  const readOnly = useReadOnlyDevice();
  return advertised && !readOnly;
}

/** The branch and commit the user confirmed: the desktop refuses the action when either differs now. */
export interface Expected {
  expectedBranch?: string;
  expectedHead?: string;
}

export type GitActionInput =
  | { action: "stage" | "unstage"; paths: string[] }
  | { action: "stageAll" | "unstageAll" }
  | { action: "generate" }
  | ({ action: "commit"; message: string; push?: boolean; createPr?: boolean } & Expected)
  | ({ action: "sync" } & Expected)
  | ({ action: "pr" } & Expected);

const PENDING_DELAY_MS = 500;
const MAX_PENDING_ROUNDS = 240;
const MAX_HELD_IDS = 32;
/** The desktop's refusal with this code; one that sends no code is told apart by how its text starts. */
function refusal(reason: unknown, code: string, start: string): boolean {
  if (!(reason instanceof Error)) return false;
  const sent = (reason as { code?: unknown }).code;
  return sent === code || (sent === undefined && reason.message.startsWith(start));
}

/** Another branch or commit than the one confirmed (`refuse_if_moved` in `mobile/project.rs`). */
export function isRepositoryChanged(reason: unknown): boolean {
  return refusal(reason, "repository_changed", "The repository changed");
}

/** The desktop will not resume the commit of an earlier try (`still_at_commit` there). */
function isCommitAlreadyMade(reason: unknown): boolean {
  return refusal(reason, "commit_already_made", "The commit was already made");
}

function abortedError(): Error {
  return new Error("The request was cancelled");
}

/** Resolves after `ms`, or at once when `signal` aborts. */
function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) return resolve();
    const done = () => {
      clearTimeout(timer);
      signal.removeEventListener("abort", done);
      resolve();
    };
    const timer = setTimeout(done, ms);
    signal.addEventListener("abort", done, { once: true });
  });
}

export interface GitActionOptions {
  /** Ends the call, and the polling of a `{pending: true}` job, when it aborts. */
  signal?: AbortSignal;
  /** Files are staged: a commit and push confirmed at another HEAD than its first try is then a new command. */
  staged?: boolean;
}

interface ProjectGitState {
  /** Command ids, with what was sent under each, held per call signature until the call succeeds. */
  ids: Map<string, { id: string; params: object }>;
  /** The end of the calls queued for this project: the next call waits for it. */
  tail: Promise<unknown>;
}

// One state per connection and project, so every runner of the project (the staging list, the action bar, the
// commit dialog) shares one id map and one queue: a generate or commit never overtakes a stage call in flight.
const projectStates = new WeakMap<object, Map<string, ProjectGitState>>();

function projectState(client: object, projectId: string): ProjectGitState {
  let byProject = projectStates.get(client);
  if (!byProject) {
    byProject = new Map();
    projectStates.set(client, byProject);
  }
  let state = byProject.get(projectId);
  if (!state) {
    state = { ids: new Map(), tail: Promise.resolve() };
    byProject.set(projectId, state);
  }
  return state;
}

/**
 * Runs `project.gitAction`. Calls for one project (on one connection) run one after the other. A long job
 * answers `{pending: true}`: the call is sent again under the SAME command id until the desktop has its answer.
 * The id belongs to the call's signature (like `Mutator` in `data/mutations.ts`): it is kept until the call
 * succeeds, so a retry after a failure or a Stop is the same command to the desktop. A failed commit's id is also
 * dropped once a stage, unstage, sync or PR succeeds, or once the desktop refuses to resume it. The polling ends when `options.signal` aborts and when the
 * component unmounts.
 */
export function useRunGitAction(projectId: string) {
  const client = useLinkConnection();
  const lifetime = useRef<AbortController | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    lifetime.current = controller;
    return () => controller.abort();
  }, []);
  return useCallback(
    (input: GitActionInput, options: GitActionOptions = {}): Promise<{ message?: string; url?: string }> => {
      const state = projectState(client, projectId);
      const params = { projectId, ...input };
      // A commit that pushes may have to resume after its own commit moved HEAD, so a retry on the same branch is
      // the same command, sent as first confirmed.
      const resumes = input.action === "commit" && (input.push || input.createPr);
      const signature = JSON.stringify(resumes ? { ...params, expectedHead: undefined } : params);
      // One signal for the caller's and the component's lifetime; its listeners go when the call settles.
      const controller = new AbortController();
      const abort = () => controller.abort();
      const sources = [options.signal, lifetime.current?.signal].filter((source): source is AbortSignal => !!source);
      for (const source of sources) {
        if (source.aborted) controller.abort();
        else source.addEventListener("abort", abort, { once: true });
      }
      const { signal } = controller;
      const execute = async (): Promise<{ message?: string; url?: string }> => {
        let held = state.ids.get(signature);
        // HEAD moved and there is something new to commit: the held id would answer for the old commit.
        const head = (sent: object) => (sent as Expected).expectedHead;
        if (held && resumes && options.staged && head(held.params) !== head(params)) held = undefined;
        if (!held) {
          held = { id: makeCommandId(), params };
          state.ids.set(signature, held);
          if (state.ids.size > MAX_HELD_IDS) {
            const oldest = state.ids.keys().next().value;
            if (oldest !== undefined) state.ids.delete(oldest);
          }
        }
        const command = held;
        for (let round = 0; round < MAX_PENDING_ROUNDS; round += 1) {
          if (signal.aborted) throw abortedError();
          const request = client.request("project.gitAction", command.params, { id: command.id, signal }).catch((reason: unknown) => {
            // The desktop will not resume that commit, or the user has to confirm what is there now: pressing again
            // is a new command.
            if (isCommitAlreadyMade(reason) || isRepositoryChanged(reason)) state.ids.delete(signature);
            throw reason;
          });
          const result = (await request) as { pending?: boolean; message?: string; url?: string };
          if (!result.pending) {
            state.ids.delete(signature);
            // Staging or syncing moved things on: the next commit is a new command, not a retry of a failed one
            // (the desktop refuses to resume an old commit over different changes).
            if (input.action !== "commit" && input.action !== "generate") {
              for (const held of state.ids.keys()) if (held.includes('"action":"commit"')) state.ids.delete(held);
            }
            return result;
          }
          await sleep(PENDING_DELAY_MS, signal);
        }
        throw new Error("The desktop is still working on this. Check the Git status in a moment.");
      };
      const task = state.tail.then(execute);
      state.tail = task.catch(() => undefined);
      return task.finally(() => {
        for (const source of sources) source.removeEventListener("abort", abort);
      });
    },
    [client, projectId],
  );
}
