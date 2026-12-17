// The Edit Mono groups that come from `mono.profile` and not from the catalog: the heartbeat, the switch for messages from
// other Monos (both saved through `mono.update`) and, for a device that cannot change the browser (see MonoBrowserSection), the Mono's browser as READ ONLY text: the browser, its trust
// level and its origin rules are changed on the computer and never over this link (H-03, G4). A desktop that does not
// send these fields (an older one) shows none of the groups.
import { useState } from "react";
import { MONO_HEARTBEAT_MINUTES, type MonoBrowserStatus, type MonoHardRule } from "@monoptah/protocol";
import { useLinkQuery } from "@/data";
import { cn } from "@/lib/utils";
import { Notice } from "@/ui/Notice";
import { Switch } from "@/ui/switch";
import { Group } from "./MonoPage";
import { RadioGroup, radioTabIndex } from "./RadioGroup";

type Minutes = (typeof MONO_HEARTBEAT_MINUTES)[number];

/** The desktop's labels for an interval: 15m, 30m, 1h, 2h. */
export const heartbeatLabel = (minutes: number) => (minutes === 0 ? "Off" : minutes < 60 ? `${minutes}m` : `${minutes / 60}h`);

const isMinutes = (value: number): value is Minutes => (MONO_HEARTBEAT_MINUTES as readonly number[]).includes(value);

/** `save` is the editor's `mono.update`: it runs `onFail` when the desktop refuses, so the control can go back. */
export interface RemoteSettingsProps {
  monoId: string;
  save: (change: { heartbeatMinutes?: Minutes; acceptPeerMessages?: boolean }, hooks: { onFail: () => void }) => void;
}

export function MonoRemoteSettings({ monoId, save }: RemoteSettingsProps) {
  const profile = useLinkQuery("mono.profile", { monoId });
  const data = profile.data;
  if (!data) return null;
  return (
    <>
      {typeof data.heartbeatMinutes === "number" ? <HeartbeatGroup minutes={data.heartbeatMinutes} offered={data.heartbeatIntervals} save={save} /> : null}
      {typeof data.acceptPeerMessages === "boolean" ? <PeerMessagesGroup accepts={data.acceptPeerMessages} save={save} /> : null}
      {data.hardRules && data.hardRules.length > 0 ? <HardRulesGroup rules={data.hardRules} /> : null}
    </>
  );
}

/** The hard rules every Mono keeps (six today), as text: neither the Mono nor this device can change them. */
export function HardRulesGroup({ rules }: { rules: readonly MonoHardRule[] }) {
  // Today the desktop sends five rules (never merge, never force-push, payments always ask, never type
  // credentials, never delete without asking); the group renders whatever it sends.
  const title = rules.length === 1 ? "Hard rule" : "Hard rules";
  return (
    <Group title={title}>
      <ul data-testid="mono-hard-rules" aria-label={title} className="flex flex-col">
        {rules.map((rule) => (
          <li key={rule.id} className="px-2 py-2">
            <span className="block text-row">{rule.title}</span>
            {rule.enforced ? <span className="block text-meta text-muted-text">{rule.enforced}</span> : null}
          </li>
        ))}
      </ul>
    </Group>
  );
}

function HeartbeatGroup({ minutes, offered, save }: { minutes: number; offered: readonly number[] | undefined; save: RemoteSettingsProps["save"] }) {
  // The value shown while a save is in flight; the desktop's own value takes over once the profile is read again.
  const [chosen, setChosen] = useState<{ from: number; value: number } | null>(null);
  const shown = chosen && chosen.from === minutes ? chosen.value : minutes;
  // Only values the desktop's settings offer (and the protocol allows) are listed, off first.
  const options = [0, ...(offered ?? MONO_HEARTBEAT_MINUTES).filter((value) => value > 0 && isMinutes(value))];
  const pick = (value: number) => {
    if (value === shown || !isMinutes(value)) return;
    setChosen({ from: minutes, value });
    save({ heartbeatMinutes: value }, { onFail: () => setChosen(null) });
  };
  const known = options.includes(shown);
  return (
    <>
      <Group title="Heartbeat">
        <RadioGroup aria-label="Heartbeat" className="flex flex-wrap gap-2 p-1.5">
          {options.map((value, index) => {
            const selected = value === shown;
            return (
              <button
                key={value}
                type="button"
                role="radio"
                aria-checked={selected}
                aria-label={value === 0 ? "Heartbeat off" : `Heartbeat after ${heartbeatLabel(value)} quiet`}
                tabIndex={radioTabIndex(selected, index, known)}
                onClick={() => pick(value)}
                className={cn("min-h-11 min-w-14 rounded-pill border border-stroke px-3 text-row hover:bg-selection pointer-fine:min-h-9", selected && "border-[var(--accent-color)] bg-selection font-medium")}
              >
                {heartbeatLabel(value)}
              </button>
            );
          })}
        </RadioGroup>
      </Group>
      <p className="-mt-2 px-1 text-meta text-muted-text">When it has been quiet for this long, it looks over its recent work, sessions you left, your notes and inbox, and suggests what to do next. It never acts without asking.</p>
    </>
  );
}

function PeerMessagesGroup({ accepts, save }: { accepts: boolean; save: RemoteSettingsProps["save"] }) {
  const [chosen, setChosen] = useState<{ from: boolean; value: boolean } | null>(null);
  const shown = chosen && chosen.from === accepts ? chosen.value : accepts;
  return (
    <>
      <Group title="Other Monos">
        <div className="flex min-h-11 items-center gap-3 px-2 py-1.5">
          <label htmlFor="mono-accept-peer-messages" className="min-w-0 flex-1 text-row">
            Messages from other Monos
          </label>
          <Switch
            id="mono-accept-peer-messages"
            checked={shown}
            onCheckedChange={(value) => {
              setChosen({ from: accepts, value });
              save({ acceptPeerMessages: value }, { onFail: () => setChosen(null) });
            }}
          />
        </div>
      </Group>
      <p className="-mt-2 px-1 text-meta text-muted-text">Other Monos can hand it a task with monos.send. It works on them only in its own projects, ranks them below your instructions, and they show in its chat.</p>
    </>
  );
}

const TRUST_NOTE: Record<MonoBrowserStatus["trust"], string> = {
  "read-only": "Reads and navigates; never clicks, types or changes a page.",
  act: "Acts for you inside the task and asks before risky steps.",
  "full-auto": "Acts and approves risky steps itself; payments, card numbers, banking sites, account-security changes and steps a page seems to steer still ask.",
};

/** What the Mono's browser is set to, as text. There is nothing to press: it is changed on the computer. */
export function BrowserStatusGroup({ browser }: { browser: MonoBrowserStatus }) {
  const row = "flex items-baseline justify-between gap-3 px-2 py-2 text-row";
  return (
    <>
      <Group title="Browser">
        <dl data-testid="mono-browser-status">
          <div className={row}>
            <dt>Browser</dt>
            <dd className="text-muted-text">{browser.enabled ? "On" : "Off"}</dd>
          </div>
          {browser.enabled ? (
            <>
              <div className={row}>
                <dt>Profile</dt>
                <dd className="min-w-0 truncate text-muted-text">{browser.profile ?? "None chosen"}</dd>
              </div>
              <div className={row}>
                <dt>Trust</dt>
                <dd className="text-muted-text">{browser.trustLabel}</dd>
              </div>
              <div className="px-2 pb-1 text-meta text-muted-text">{TRUST_NOTE[browser.trust]}</div>
              <OriginRow label="Allowed sites" count={browser.allowedCount} origins={browser.allowedOrigins} empty="Any site" />
              <OriginRow label="Blocked sites" count={browser.blockedCount} origins={browser.blockedOrigins} empty="None" />
            </>
          ) : null}
        </dl>
        {browser.enabled ? <RecentActivity activity={browser.activity} /> : null}
      </Group>
      <Notice>Change these on the computer.</Notice>
    </>
  );
}

/** The Mono's last browser steps, shared by the read-only status and the editable Browser section. */
export function RecentActivity({ activity }: { activity: MonoBrowserStatus["activity"] }) {
  return (
    <div className="border-t border-stroke px-2 py-2">
      <h3 className="text-label font-medium text-muted-text">Recent activity</h3>
      {activity.length === 0 ? (
        <p className="py-1 text-small text-muted-text">Nothing yet</p>
      ) : (
        <ul className="flex flex-col gap-1 py-1">
          {activity.map((entry, index) => (
            <li key={`${entry.at}-${index}`} className="flex gap-2 text-small">
              <span className="shrink-0 text-muted-text">{new Date(entry.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</span>
              <span className="min-w-0 flex-1 truncate">{[entry.tool, entry.summary, entry.site].filter(Boolean).join("  ")}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function OriginRow({ label, count, origins, empty }: { label: string; count: number; origins: readonly string[]; empty: string }) {
  return (
    <div className="px-2 py-2 text-row">
      <div className="flex items-baseline justify-between gap-3">
        <dt>{label}</dt>
        <dd className="text-muted-text">{count === 0 ? empty : count}</dd>
      </div>
      {origins.length > 0 ? (
        <ul className="mt-1 flex flex-col gap-0.5 text-small text-muted-text">
          {origins.map((origin) => (
            <li key={origin} className="truncate">
              {origin}
            </li>
          ))}
          {count > origins.length ? <li>and {count - origins.length} more</li> : null}
        </ul>
      ) : null}
    </div>
  );
}
