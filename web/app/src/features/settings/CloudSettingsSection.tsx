// Settings > Cloud of a desktop, without anything that carries a secret (security.md T19). The web
// may see the Docker accounts (Docker ID, status, expiry, what uses them), pick a project's account,
// remove an account after the desktop's own confirmation, turn "Copy my Claude setup" and the
// CLAUDE.md copy on or off, and edit a project's codespace settings. Adding or replacing an account,
// its token and the GitHub sign-in are the desktop's alone: there is no field here that takes a token.
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { CloudRemovalPlan, CloudSettingsState } from "@monoptah/protocol";
import { useLink } from "@/link/store";
import { Button } from "@/ui/button";
import { Checkbox } from "@/ui/Checkbox";
import { ConfirmDialog } from "@/ui/ConfirmDialog";
import { Field } from "@/ui/Field";
import { Notice } from "@/ui/Notice";
import { SegmentedControl } from "@/ui/SegmentedControl";
import { SETTINGS_ANCHOR, SettingsCard, SettingsRow } from "@/ui/SettingsCard";
import { Switch } from "@/ui/switch";
import { DesktopLinkError, type DesktopLink } from "./desktopLink";
import { cloudSettingsQuery } from "./desktopQueries";
import { useAction } from "./useAction";

type Project = CloudSettingsState["projects"][number];
type Account = CloudSettingsState["dockerAccounts"][number];

export const CLOUD_SCOPED = "This device sees only some projects, so the Claude setup copy and the Docker accounts are changed on the desktop.";
export const CLOUD_READ_ONLY = "Control access is needed to change the cloud settings from here.";
export const CLOUD_FOOTNOTE = "Adding or replacing a Docker account, its token and the GitHub sign-in stay on the desktop. Nothing here sends or shows a token.";
const NO_SANDBOX = "Set up this project's Docker sandbox on the desktop first.";
const MACHINE_PATTERN = /^[A-Za-z0-9_-]{1,64}$/;

/** The desktop's own refusal text when it sent one; otherwise a generic line. */
function cloudError(error: unknown): string {
  if (error instanceof DesktopLinkError) {
    if (error.code === "desktop_offline" || error.code === "closed") return "The desktop is not connected.";
    if (error.code === "read_only") return CLOUD_READ_ONLY;
    if (error.code === "not_selected") return CLOUD_SCOPED;
    if (error.code === "forbidden") return "The desktop does not allow this from the web.";
    if (error.message) return error.message;
  }
  return "Could not change the cloud settings. Try again.";
}

function expiryText(expiresAt: number | null): string {
  return expiresAt === null ? "Expiry not known" : `Expires ${new Date(expiresAt).toISOString().slice(0, 10)}`;
}

/** "Cloud" card group of the desktop settings page. */
export function CloudSettingsSection({ id, desktopId, link, pending = false }: { id?: string; desktopId: string; link: DesktopLink | null; pending?: boolean }) {
  const permission = useLink(desktopId, (state) => state.permission);
  const queryClient = useQueryClient();
  const query = useQuery({ ...cloudSettingsQuery(desktopId, link as DesktopLink), enabled: link !== null });
  const canControl = permission === "control";
  const data = query.data;

  /** Every successful change answers with the fresh state: show it. */
  const setState = (state: CloudSettingsState) => {
    if (link) queryClient.setQueryData(cloudSettingsQuery(desktopId, link).queryKey, state);
  };
  /** The read after a removal failed: mark the list stale so it is read again, instead of showing the removed account. */
  const refreshFailed = () => {
    if (link) void queryClient.invalidateQueries({ queryKey: cloudSettingsQuery(desktopId, link).queryKey });
  };

  if (!link || !data) {
    return (
      <SettingsCard id={id} className={SETTINGS_ANCHOR} title="Cloud">
        {!link ? (
          <SettingsRow icon="cloud" title="Cloud settings" description={pending ? "Checking..." : "Needs a connection to the desktop"} />
        ) : query.isError ? (
          <Notice variant="error" className="my-1.5">
            Could not read the cloud settings from the desktop. An older desktop app may not offer them yet.
          </Notice>
        ) : (
          <SettingsRow icon="cloud" title="Cloud settings" description="Checking..." />
        )}
      </SettingsCard>
    );
  }

  return (
    <>
      <GlobalCard id={id} data={data} link={link} canControl={canControl && !data.scoped} onState={setState} />
      <AccountsCard data={data} link={link} canControl={canControl && !data.scoped} onState={setState} onRefreshFailed={refreshFailed} />
      {data.projects.map((project) => (
        <ProjectCard key={project.projectId} project={project} data={data} link={link} canControl={canControl} onState={setState} />
      ))}
    </>
  );
}

interface CardProps {
  data: CloudSettingsState;
  link: DesktopLink;
  canControl: boolean;
  onState: (state: CloudSettingsState) => void;
}

function GlobalCard({ id, data, link, canControl, onState }: CardProps & { id?: string }) {
  const action = useAction(cloudError);
  const [noticeOpen, setNoticeOpen] = useState(false);
  const { copyClaudeSetup: kit, github } = data;

  async function change(params: { copyClaudeSetup?: boolean; copyInstructions?: boolean; acknowledgeNotice?: boolean }): Promise<boolean> {
    return action.run(async () => onState(await link.call("cloudSettings.update", params)));
  }

  return (
    <SettingsCard id={id} className={SETTINGS_ANCHOR} title="Cloud" footnote={CLOUD_FOOTNOTE}>
      <SettingsRow
        icon="cloud"
        title="GitHub Codespaces"
        description="Uses the GitHub account signed in on the desktop. Signing in happens there."
        trailing={github.signedIn ? `Signed in${github.user ? ` as ${github.user}` : ""}${github.codespaceScope ? "" : ", codespace scope missing"}` : "Not signed in"}
      />
      <SettingsRow
        icon="cloud"
        title="Copy my Claude setup"
        description="Applies to every new codespace and Docker sandbox. Each start can still turn it off."
        trailing={
          <Switch
            checked={kit.enabled}
            disabled={!canControl || action.busy}
            aria-label="Copy my Claude setup"
            onCheckedChange={(on) => {
              if (on && !kit.noticeAccepted) setNoticeOpen(true);
              else void change({ copyClaudeSetup: on });
            }}
          />
        }
      />
      <SettingsRow
        icon="cloud"
        title="Copy my instructions (CLAUDE.md)"
        description="Carries your CLAUDE.md with its imports and rules when the setup is copied."
        trailing={<Switch checked={kit.instructions} disabled={!canControl || action.busy} aria-label="Copy my instructions (CLAUDE.md)" onCheckedChange={(on) => void change({ copyInstructions: on })} />}
      />
      {!canControl ? (
        <Notice variant="info" className="my-1.5">
          {data.scoped ? CLOUD_SCOPED : CLOUD_READ_ONLY}
        </Notice>
      ) : null}
      {action.error && !noticeOpen ? (
        <Notice variant="error" className="my-1.5">
          {action.error}
        </Notice>
      ) : null}
      <ConfirmDialog
        open={noticeOpen}
        onOpenChange={setNoticeOpen}
        title="Copy my Claude setup?"
        description={kit.notice}
        confirmLabel="Turn on"
        busy={action.busy}
        error={action.error}
        onConfirm={() =>
          void change({ copyClaudeSetup: true, acknowledgeNotice: true }).then((done) => {
            if (done) setNoticeOpen(false);
          })
        }
      />
    </SettingsCard>
  );
}

function AccountsCard({ data, link, canControl, onState, onRefreshFailed }: CardProps & { onRefreshFailed: () => void }) {
  const [removing, setRemoving] = useState<Account | null>(null);
  return (
    <SettingsCard id="desktop-cloud-accounts" className={SETTINGS_ANCHOR} title="Docker accounts">
      {data.dockerAccounts.length === 0 ? <SettingsRow icon="cloud" title="No Docker accounts yet" description="Add one on the desktop." /> : null}
      {data.dockerAccounts.map((account) => (
        <SettingsRow
          key={account.id}
          icon="cloud"
          title={account.dockerId}
          description={`${account.statusLabel}. ${expiryText(account.expiresAt)}. ${account.usedBy.length > 0 ? `Used by: ${account.usedBy.join(", ")}` : "Not used"}`}
          trailing={
            canControl ? (
              <Button type="button" size="sm" variant="outline" aria-label={`Remove ${account.dockerId}`} onClick={() => setRemoving(account)}>
                Remove
              </Button>
            ) : null
          }
        />
      ))}
      {removing ? (
        <RemoveDialog
          account={removing}
          link={link}
          onClose={() => setRemoving(null)}
          onDone={() => {
            setRemoving(null);
            // A dropped link must not leave the removed account listed or reject unhandled.
            link.call("cloudSettings.get", {}).then(onState, onRefreshFailed);
          }}
        />
      ) : null}
    </SettingsCard>
  );
}

/** The native removal flow: plan, show what it touches, then apply only that plan. */
function RemoveDialog({ account, link, onClose, onDone }: { account: Account; link: DesktopLink; onClose: () => void; onDone: () => void }) {
  const action = useAction(cloudError);
  const [plan, setPlan] = useState<CloudRemovalPlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [changed, setChanged] = useState(false);
  const [deleteSandboxes, setDeleteSandboxes] = useState(false);

  // Ask the desktop for the plan once, when the dialog opens. It reads the cloud and changes nothing.
  useEffect(() => {
    let active = true;
    link.call("cloudSettings.removePlan", { accountId: account.id }).then(
      (next) => active && setPlan(next),
      (error: unknown) => active && setPlanError(cloudError(error)),
    );
    return () => {
      active = false;
    };
  }, [link, account.id]);

  const canDelete = plan !== null && plan.live.length > 0 && plan.checkError === null;

  async function confirm(): Promise<void> {
    if (!plan) return;
    await action.run(async () => {
      const result = await link.call("cloudSettings.removeAccount", { accountId: account.id, planId: plan.planId, deleteSandboxes: canDelete && deleteSandboxes });
      if (result.outcome === "changed") {
        setPlan(result.plan);
        setChanged(true);
        setDeleteSandboxes(false);
        return;
      }
      onDone();
    });
  }

  return (
    <ConfirmDialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={`Remove ${account.dockerId}?`}
      destructive
      confirmLabel="Remove account"
      confirmDisabled={plan === null}
      busy={action.busy}
      error={planError ?? action.error}
      description={
        plan === null ? (
          planError ? null : (
            "Checking which sandboxes use this account..."
          )
        ) : (
          <span className="flex flex-col gap-2">
            {changed ? <span className="font-semibold">Something changed while you were deciding. Review this again before you remove the account.</span> : null}
            {plan.lines.map((line) => (
              <span key={line} className="block">
                {line}
              </span>
            ))}
            {canDelete ? (
              <Checkbox
                checked={deleteSandboxes}
                onChange={(event) => setDeleteSandboxes(event.target.checked)}
                label={`Also delete the ${plan.live.length === 1 ? "sandbox" : `${plan.live.length} sandboxes`} that still ${plan.live.length === 1 ? "exists" : "exist"} on the cloud`}
              />
            ) : null}
          </span>
        )
      }
      onConfirm={() => void confirm()}
    />
  );
}

const SELECT_CLASS = "min-h-11 w-full min-w-0 rounded-row border border-stroke bg-fill px-4 py-2 text-row text-content disabled:pointer-events-none disabled:opacity-40 pointer-fine:min-h-9";

function ProjectCard({ project, data, link, canControl, onState }: CardProps & { project: Project }) {
  const action = useAction(cloudError);
  const { min, max } = data.codespaceIdleMinutes;
  const [form, setForm] = useState({
    machine: project.codespace.machine ?? "",
    idle: String(project.codespace.idleTimeoutMinutes),
    baseRef: project.codespace.baseRef,
    devcontainerPath: project.codespace.devcontainerPath,
  });
  const [errors, setErrors] = useState<Partial<Record<keyof typeof form, string>>>({});
  const [saved, setSaved] = useState(false);

  const call = (params: { defaultBackend?: "codespace" | "sandbox"; dockerAccount?: string | null; codespace?: { baseRef: string; devcontainerPath: string; machine: string | null; idleTimeoutMinutes: number } }) =>
    action.run(async () => onState(await link.call("cloudSettings.update", { projectId: project.projectId, ...params })));

  function validate(): { baseRef: string; devcontainerPath: string; machine: string | null; idleTimeoutMinutes: number } | null {
    const next: typeof errors = {};
    const idle = Number(form.idle);
    if (!Number.isInteger(idle) || idle < min || idle > max) next.idle = `Stop when idle must be between ${min} and ${max} minutes.`;
    const machine = form.machine.trim();
    if (machine && !MACHINE_PATTERN.test(machine)) next.machine = "The machine type contains invalid characters.";
    const path = form.devcontainerPath.trim();
    if (path && (path.startsWith("/") || path.includes(".."))) next.devcontainerPath = "The devcontainer path must be relative to the repository root.";
    const ref = form.baseRef.trim();
    if (ref && /[\s~^:?*[\\]/.test(ref)) next.baseRef = "The base branch contains invalid characters.";
    setErrors(next);
    if (Object.keys(next).length > 0) return null;
    return { baseRef: ref, devcontainerPath: path, machine: machine || null, idleTimeoutMinutes: idle };
  }

  async function save(): Promise<void> {
    setSaved(false);
    const codespace = validate();
    if (!codespace) return;
    if (await call({ codespace })) setSaved(true);
  }

  const off = !canControl || action.busy;
  const edit = (key: keyof typeof form) => (event: { target: { value: string } }) => {
    setSaved(false);
    setForm((old) => ({ ...old, [key]: event.target.value }));
  };

  return (
    <SettingsCard title={`Cloud: ${project.name}`} className={SETTINGS_ANCHOR}>
      <SettingsRow
        icon="cloud"
        title="Default backend"
        description="Where a new cloud session of this project starts."
        trailing={
          <SegmentedControl
            label={`Default backend of ${project.name}`}
            options={[
              { value: "codespace", label: "Codespace" },
              { value: "sandbox", label: "Docker Sandbox" },
            ]}
            value={project.defaultBackend}
            disabled={off}
            onChange={(value) => void call({ defaultBackend: value })}
          />
        }
      />
      <div className="flex flex-col gap-1.5 px-1.5 py-2">
        <label htmlFor={`docker-account-${project.projectId}`} className="text-label font-medium text-content">
          Docker account
        </label>
        <select
          id={`docker-account-${project.projectId}`}
          className={SELECT_CLASS}
          value={project.dockerAccount ?? ""}
          disabled={off || !project.sandboxConfigured}
          onChange={(event) => void call({ dockerAccount: event.target.value === "" ? null : event.target.value })}
        >
          <option value="">No Docker account</option>
          {data.dockerAccounts.map((account) => (
            <option key={account.id} value={account.id}>
              {account.dockerId}
            </option>
          ))}
        </select>
        <p className="text-caption text-muted-text">{project.sandboxConfigured ? "Applies from the next start; running sessions keep theirs." : NO_SANDBOX}</p>
      </div>
      <div className="flex flex-col gap-3 px-1.5 py-2">
        <p className="text-label font-medium text-content">Codespace</p>
        <Field label="Machine type" value={form.machine} onChange={edit("machine")} disabled={off} error={errors.machine} hint="Empty uses the default machine." autoComplete="off" />
        <Field label="Stop when idle (minutes)" type="number" inputMode="numeric" value={form.idle} onChange={edit("idle")} disabled={off} error={errors.idle} hint={`Between ${min} and ${max}.`} />
        <Field label="Base branch" value={form.baseRef} onChange={edit("baseRef")} disabled={off} error={errors.baseRef} hint="Empty uses the branch of the project folder." autoComplete="off" />
        <Field label="Devcontainer path" value={form.devcontainerPath} onChange={edit("devcontainerPath")} disabled={off} error={errors.devcontainerPath} hint="Relative to the repository root. Empty uses the default." autoComplete="off" />
        {canControl ? (
          <div className="flex items-center gap-3">
            <Button type="button" disabled={action.busy} onClick={() => void save()}>
              Save codespace settings
            </Button>
            {saved ? <span className="text-meta text-muted-text">Saved</span> : null}
          </div>
        ) : null}
      </div>
      {action.error ? (
        <Notice variant="error" className="my-1.5">
          {action.error}
        </Notice>
      ) : null}
    </SettingsCard>
  );
}
