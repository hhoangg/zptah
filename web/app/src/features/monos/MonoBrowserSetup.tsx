// A Mono's browser settings from the web (`mono.browserSettings`, `mono.browserUpdate`), security.md "Mono browser
// setup". The desktop decides; this only offers what it would allow:
// - Lowering (turn it off, a lower level, block a site, drop an allowed site) needs Control only: a
//   remote kill-switch.
// - Raising (turn it on, choose a profile, a higher level, unblock or allow a site) needs a fresh passkey and no desktop
//   opt-in: each raise mints a single-use ticket at the Worker first. Full auto also shows the desktop's own warning,
//   and the ticket is asked for only once the user confirmed it. An older desktop that still has "Allow browser setup
//   from the web" says so (`setupAllowed: false` or no `monoBrowserSetup`): this then only lowers.
// One Browser section: the read-only status of the Mono profile is its fallback for a device that cannot change it.
import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { BrowserTrust, MonoBrowserSettingsResult, MonoBrowserStatus, ParamsOf } from "@monoptah/protocol";
import { linkKey, useLinkMutation, useLinkQuery } from "@/data";
import { isApiError } from "@/features/accounts/api";
import { ReauthCancelledError } from "@/features/accounts/queries";
import { requestMonoBrowserTicket } from "@/features/desktops/api";
import { useThisDevice } from "@/features/desktops/thisDevice";
import { useReadOnly } from "@/features/sessions/WorkspaceFrame";
import { useCapability } from "@/version";
import { Button } from "@/ui/button";
import { ConfirmDialog } from "@/ui/ConfirmDialog";
import { DelayedSpinner } from "@/ui/DelayedSpinner";
import { Icon } from "@/ui/Icon";
import { Input } from "@/ui/input";
import { Notice } from "@/ui/Notice";
import { Switch } from "@/ui/switch";
import { Group } from "./MonoPage";
import { BrowserStatusGroup, RecentActivity } from "./MonoRemoteSettings";

export type BrowserChange = Omit<ParamsOf<"mono.browserUpdate">, "monoId" | "ticket">;
type Setting = MonoBrowserSettingsResult["setting"];

/** Only an older desktop says this: current ones let a Control device raise with a passkey alone. */
export const SETUP_OFF_NOTE = "Update zptah on the computer to turn the browser on or raise it from here.";

const RANK: Record<BrowserTrust, number> = { "read-only": 0, act: 1, "full-auto": 2 };
const LEVEL_LABELS: Record<BrowserTrust, string> = { "read-only": "Read only", act: "Act for me", "full-auto": "Full auto" };

/** `https://host` for what the user typed, or null. The desktop normalizes again; this only keeps the lists tidy. */
export function originOf(text: string): string | null {
  const trimmed = text.trim();
  if (!trimmed || /[*;\s]/.test(trimmed)) return null;
  try {
    const url = new URL(trimmed.includes("://") ? trimmed : `https://${trimmed}`);
    return url.protocol === "http:" || url.protocol === "https:" ? url.origin : null;
  } catch {
    return null;
  }
}

/** Whether `change` raises `before`: the same rule as the desktop's (`web_setup::raises`), to know when a ticket is needed. */
export function raises(before: Setting, change: BrowserChange): boolean {
  if (change.enabled === true && !before.enabled) return true;
  if (change.profileId !== undefined && change.profileId !== before.profileId) return true;
  const had = before.allowedProfileIds ?? [before.profileId];
  if ((change.allowedProfileIds ?? []).some((id) => !had.includes(id))) return true;
  // Taking the default off passes it to another profile: that is choosing one.
  if (change.allowedProfileIds && change.profileId === undefined && !change.allowedProfileIds.includes(before.profileId)) return true;
  if (change.trust !== undefined && RANK[change.trust] > RANK[before.trust]) return true;
  if ((change.removeBlocked ?? []).some((origin) => before.blockedOrigins.includes(origin))) return true;
  // An empty allowed list allows every site: a first entry narrows it. Only a list that restricts can be widened or opened.
  if (before.allowedOrigins.length === 0) return false;
  const added = (change.addAllowed ?? []).some((origin) => !before.allowedOrigins.includes(origin));
  const remaining = before.allowedOrigins.filter((origin) => !(change.removeAllowed ?? []).includes(origin));
  return added || (remaining.length === 0 && (change.addAllowed ?? []).length === 0);
}

function failure(error: unknown): string {
  if (error instanceof ReauthCancelledError) return "Passkey confirmation was cancelled. Try again to retry.";
  if (isApiError(error, "rate_limited")) return "Too many attempts. Wait a few minutes and try again.";
  const code = (error as { code?: unknown } | null)?.code;
  if (code === "disabled") return SETUP_OFF_NOTE;
  if (code === "fresh_required") return "Confirm with your passkey and try again.";
  if (code === "not_found") return "Choose a browser profile the computer knows.";
  return error instanceof Error && error.message ? error.message : "Could not change the browser.";
}

/** Whether this device may see the Browser controls at all: Control, and a desktop that answers them. */
export function useMonoBrowserAvailable(): boolean {
  const capable = useCapability("monoBrowser");
  const readOnly = useReadOnly();
  return capable && !readOnly;
}

/**
 * Sends one change. A raise asks the Worker for a ticket first (a passkey prompt when the server wants one); a
 * lowering goes straight to the desktop. The answer is the new setting.
 */
export function useBrowserChange(desktopId: string, monoId: string) {
  const queryClient = useQueryClient();
  const device = useThisDevice();
  const update = useLinkMutation("mono.browserUpdate");
  return async (before: Setting, change: BrowserChange): Promise<MonoBrowserSettingsResult> => {
    let ticket: string | undefined;
    if (raises(before, change)) {
      if (!device?.deviceId) throw new Error("This browser is not registered with your account yet.");
      ticket = await requestMonoBrowserTicket(desktopId, device.deviceId, monoId);
    }
    const result = await update.mutateAsync({ monoId, ...change, ...(ticket ? { ticket } : {}) });
    queryClient.setQueryData(linkKey(desktopId, "mono.browserSettings", { monoId }), result);
    return result;
  };
}

/**
 * The one Browser section of Edit Mono. A device that may change the browser gets the controls (the values come from
 * `mono.browserSettings`) with the recent activity of the profile's status; any other device gets the read-only status
 * of `mono.profile` and "Change these on the computer".
 */
export function MonoBrowserSection({ desktopId, monoId }: { desktopId: string; monoId: string }) {
  const available = useMonoBrowserAvailable();
  const browser = useLinkQuery("mono.profile", { monoId }).data?.browser;
  if (!available) return browser ? <BrowserStatusGroup browser={browser} /> : null;
  return <BrowserSettings desktopId={desktopId} monoId={monoId} status={browser} />;
}

function BrowserSettings({ desktopId, monoId, status }: { desktopId: string; monoId: string; status: MonoBrowserStatus | undefined }) {
  const settings = useLinkQuery("mono.browserSettings", { monoId }, { staleTime: 0, refetchOnMount: "always" });
  const setupCapability = useCapability("monoBrowserSetup");
  const severalCapability = useCapability("monoBrowserProfiles");
  const send = useBrowserChange(desktopId, monoId);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [warning, setWarning] = useState(false);
  const [blockText, setBlockText] = useState("");
  const [allowText, setAllowText] = useState("");

  if (!settings.data) {
    // The settings could not be read: the profile's status is the fallback for the current values.
    if (settings.isError && status) return <BrowserStatusGroup browser={status} />;
    return (
      <Group title="Browser">
        {settings.isError ? <p className="px-2 py-3 text-small text-muted-text">Could not read the browser settings.</p> : <DelayedSpinner label="Loading the browser settings" className="m-3" />}
      </Group>
    );
  }
  const data = settings.data;
  const setting = data.setting;
  const canRaise = data.setupAllowed && setupCapability;
  // An older desktop sends no list and refuses the key: it keeps the single choice.
  const several = severalCapability ? setting.allowedProfileIds : undefined;
  const run = async (change: BrowserChange) => {
    setBusy(true);
    setError(null);
    try {
      await send(setting, change);
    } catch (reason) {
      setError(failure(reason));
    } finally {
      setBusy(false);
    }
  };
  const allowed = (change: BrowserChange) => canRaise || !raises(setting, change);
  const pickLevel = (trust: BrowserTrust) => {
    if (trust === setting.trust) return;
    if (trust === "full-auto") {
      setWarning(true);
      return;
    }
    void run({ trust });
  };
  const addOrigin = (list: "blocked" | "allowed") => {
    const origin = originOf(list === "blocked" ? blockText : allowText);
    if (!origin) {
      setError("Enter a site such as https://example.com");
      return;
    }
    if (list === "blocked") {
      setBlockText("");
      void run({ addBlocked: [origin] });
    } else {
      setAllowText("");
      void run({ addAllowed: [origin] });
    }
  };

  return (
    <>
      <Group title="Browser">
        <div data-testid="mono-browser-setup" className="flex flex-col gap-3 px-1 py-2">
          {!canRaise ? <p className="text-small text-muted-text">{SETUP_OFF_NOTE}</p> : null}
          <label className="flex min-h-11 items-center gap-3">
            <span className="min-w-0 flex-1 text-row">Use the browser</span>
            <Switch
              aria-label="Use the browser"
              checked={setting.enabled}
              disabled={busy || !allowed({ enabled: !setting.enabled })}
              onCheckedChange={(on) => void run({ enabled: on })}
            />
          </label>

          <div className="flex flex-col gap-1">
            <span className="text-label text-muted-text">{several ? "Browser profiles" : "Browser profile"}</span>
            {data.profiles.length === 0 ? (
              <p className="text-small text-muted-text">The computer knows no Ardia profile yet. Open Ardia on the computer, then come back.</p>
            ) : several ? (
              <ProfileList
                profiles={data.profiles}
                allowed={several}
                defaultId={setting.profileId}
                enabled={setting.enabled}
                busy={busy}
                canRaise={canRaise}
                onChange={(change) => void run(change)}
              />
            ) : (
              <select
                aria-label="Browser profile"
                className="min-h-11 rounded-row border border-stroke bg-transparent px-2 text-row"
                value={setting.profileId}
                disabled={busy || !canRaise}
                onChange={(event) => void run({ profileId: event.target.value })}
              >
                {setting.profileId ? null : <option value="">Choose a profile</option>}
                {data.profiles.map((profile) => (
                  <option key={profile.id} value={profile.id}>
                    {profile.name}
                  </option>
                ))}
              </select>
            )}
          </div>

          <div role="radiogroup" aria-label="Trust level" className="flex flex-col gap-1">
            <span className="text-label text-muted-text">Trust level</span>
            {(["read-only", "act", "full-auto"] as const).map((trust) => {
              const level = data.levels.find((candidate) => candidate.id === trust);
              const selected = trust === setting.trust;
              return (
                <button
                  key={trust}
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  disabled={busy || (!selected && !allowed({ trust }))}
                  onClick={() => pickLevel(trust)}
                  className="flex min-h-11 w-full items-start gap-3 rounded-row px-2 py-1.5 text-left hover:bg-selection disabled:opacity-50"
                >
                  <span className="min-w-0 flex-1">
                    <span className="block text-row">{level?.label ?? LEVEL_LABELS[trust]}</span>
                    {level?.explanation ? <span className="block text-meta text-muted-text">{level.explanation}</span> : null}
                  </span>
                  {selected ? <Icon name="check" size={16} className="mt-1 text-[color:var(--accent-color)]" /> : null}
                </button>
              );
            })}
          </div>

          <OriginList
            title="Blocked sites"
            origins={setting.blockedOrigins}
            removable={canRaise}
            busy={busy}
            text={blockText}
            onText={setBlockText}
            onAdd={() => addOrigin("blocked")}
            onRemove={(origin) => void run({ removeBlocked: [origin] })}
          />
          <OriginList
            title="Only these sites"
            origins={setting.allowedOrigins}
            removable={canRaise || setting.allowedOrigins.length > 1}
            addable={canRaise || setting.allowedOrigins.length === 0}
            busy={busy}
            text={allowText}
            onText={setAllowText}
            onAdd={() => addOrigin("allowed")}
            onRemove={(origin) => void run({ removeAllowed: [origin] })}
          />
          {error ? <Notice variant="error">{error}</Notice> : null}
        </div>
        {status?.enabled ? <RecentActivity activity={status.activity} /> : null}
      </Group>
      <p className="-mt-2 px-1 text-meta text-muted-text">Each change is shown on the computer. Turning the browser on or raising it asks for your passkey.</p>
      <ConfirmDialog
        open={warning}
        onOpenChange={setWarning}
        title="Turn on Full auto?"
        description={<span className="block">{data.fullAutoWarning}</span>}
        confirmLabel="Turn on Full auto"
        busy={busy}
        onConfirm={() => {
          setWarning(false);
          void run({ trust: "full-auto", confirmFullAuto: true });
        }}
      />
    </>
  );
}

/** The profiles the Mono may use: tick several, one of them is the default. */
function ProfileList({
  profiles,
  allowed,
  defaultId,
  enabled,
  busy,
  canRaise,
  onChange,
}: {
  profiles: MonoBrowserSettingsResult["profiles"];
  allowed: string[];
  defaultId: string;
  enabled: boolean;
  busy: boolean;
  canRaise: boolean;
  onChange: (change: BrowserChange) => void;
}) {
  const toggle = (id: string, on: boolean) => onChange({ allowedProfileIds: on ? [...allowed, id] : allowed.filter((other) => other !== id) });
  return (
    <ul aria-label="Browser profiles">
      {profiles.map((profile) => {
        const checked = allowed.includes(profile.id);
        // Taking one off only lowers, except the default, which passes to another. The last one stays while the browser is on.
        const locked = checked ? allowed.length === 1 && (enabled || !canRaise) : !canRaise;
        const removingDefault = checked && profile.id === defaultId;
        return (
          <li key={profile.id} className="flex min-h-11 items-center gap-2 px-2">
            <label className="flex min-h-11 min-w-0 flex-1 items-center gap-3">
              <input type="checkbox" checked={checked} disabled={busy || locked || (removingDefault && !canRaise)} onChange={(event) => toggle(profile.id, event.target.checked)} />
              <span className="min-w-0 truncate text-row">{profile.name}</span>
            </label>
            {profile.id === defaultId ? (
              <span className="text-meta text-muted-text">Default</span>
            ) : checked ? (
              <Button type="button" variant="ghost" disabled={busy || !canRaise} aria-label={`Make ${profile.name} the default`} onClick={() => onChange({ profileId: profile.id })}>
                Make default
              </Button>
            ) : null}
          </li>
        );
      })}
    </ul>
  );
}

function OriginList({
  title,
  origins,
  removable,
  addable = true,
  busy,
  text,
  placeholder = "https://example.com",
  onText,
  onAdd,
  onRemove,
}: {
  title: string;
  origins: string[];
  removable: boolean;
  addable?: boolean;
  busy: boolean;
  text: string;
  placeholder?: string;
  onText: (text: string) => void;
  onAdd: () => void;
  onRemove: (origin: string) => void;
}) {
  return (
    <div className="flex flex-col gap-1">
      <span className="text-label text-muted-text">{title}</span>
      <ul aria-label={title}>
        {origins.map((origin) => (
          <li key={origin} className="flex min-h-9 items-center gap-2 px-2">
            <span className="min-w-0 flex-1 truncate text-row">{origin}</span>
            <button type="button" aria-label={`Remove ${origin}`} disabled={busy || !removable} onClick={() => onRemove(origin)} className="grid size-9 place-items-center rounded-pill hover:bg-selection disabled:opacity-40">
              <Icon name="close" size={14} />
            </button>
          </li>
        ))}
      </ul>
      {addable ? (
        <form
          className="flex gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            onAdd();
          }}
        >
          <Input aria-label={`Add to ${title.toLowerCase()}`} value={text} placeholder={placeholder} disabled={busy} onChange={(event) => onText(event.target.value)} />
          <Button type="submit" variant="ghost" disabled={busy || !text.trim()}>
            Add
          </Button>
        </form>
      ) : null}
    </div>
  );
}

/**
 * The step after Create when "Use the browser" was ticked: choose one of the profiles the computer knows, confirm with
 * a passkey, and the new Mono's browser is on. "Not now" leaves it off.
 */
export function BrowserEnableStep({ desktopId, monoId, onDone }: { desktopId: string; monoId: string; onDone: () => void }) {
  const settings = useLinkQuery("mono.browserSettings", { monoId }, { staleTime: 0, refetchOnMount: "always" });
  const send = useBrowserChange(desktopId, monoId);
  const [profileId, setProfileId] = useState<string>("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const data = settings.data;
  const turnOn = async () => {
    if (!data || !profileId) return;
    setBusy(true);
    setError(null);
    try {
      await send(data.setting, { enabled: true, profileId });
      onDone();
    } catch (reason) {
      setError(failure(reason));
      setBusy(false);
    }
  };
  return (
    <div data-testid="mono-browser-enable" className="flex flex-col gap-3">
      <p className="text-row">Choose the browser profile this Mono uses. Use one kept for this Mono, without your personal or work accounts.</p>
      {!data ? (
        settings.isError ? <Notice variant="error">Could not read the browser profiles.</Notice> : <DelayedSpinner label="Loading the browser profiles" />
      ) : !data.setupAllowed ? (
        <Notice>{SETUP_OFF_NOTE}</Notice>
      ) : data.profiles.length === 0 ? (
        <Notice>The computer knows no Ardia profile yet. Open Ardia on the computer, then turn the browser on in Edit Mono.</Notice>
      ) : (
        <select aria-label="Browser profile" className="min-h-11 rounded-row border border-stroke bg-transparent px-2 text-row" value={profileId} disabled={busy} onChange={(event) => setProfileId(event.target.value)}>
          <option value="">Choose a profile</option>
          {data.profiles.map((profile) => (
            <option key={profile.id} value={profile.id}>
              {profile.name}
            </option>
          ))}
        </select>
      )}
      {error ? <Notice variant="error">{error}</Notice> : null}
      <div className="flex flex-col-reverse gap-2 min-[40rem]:flex-row min-[40rem]:justify-end">
        <Button type="button" variant="ghost" disabled={busy} onClick={onDone}>
          Not now
        </Button>
        <Button type="button" disabled={busy || !profileId || !data?.setupAllowed} aria-busy={busy} onClick={() => void turnOn()}>
          Turn on the browser
        </Button>
      </div>
    </div>
  );
}
