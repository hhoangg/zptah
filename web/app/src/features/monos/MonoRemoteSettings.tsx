// The Edit Mono groups that come from `mono.profile` and not from the catalog: the heartbeat, the switch for messages from
// other Monos (both saved through `mono.update`) and, for a device that cannot change the browser (see MonoBrowserSection), the Mono's browser as READ ONLY text: the browser, its trust
// level and its origin rules are changed on the computer and never over this link (H-03, G4). A desktop that does not
// send these fields (an older one) shows none of the groups.
import { useState } from "react";
import { MONO_AUTONOMY_LEVELS, MONO_HEARTBEAT_MINUTES, type MonoAutonomy, type MonoAutonomyLevel, type MonoBrowserStatus } from "@monoptah/protocol";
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

/** A change of a Mono's autonomy a device may send: it may only lower it (the desktop refuses a raise). */
export interface AutonomyChange {
  level?: MonoAutonomyLevel;
  classes?: Record<string, MonoAutonomyLevel | null>;
  tasks?: { name: string; level: MonoAutonomyLevel }[];
}

/** `save` is the editor's `mono.update`: it runs `onFail` when the desktop refuses, so the control can go back. */
export interface RemoteSettingsProps {
  monoId: string;
  save: (change: { heartbeatMinutes?: Minutes; acceptPeerMessages?: boolean; autonomy?: AutonomyChange }, hooks: { onFail: () => void }) => void;
}

export function MonoRemoteSettings({ monoId, save }: RemoteSettingsProps) {
  const profile = useLinkQuery("mono.profile", { monoId });
  const data = profile.data;
  if (!data) return null;
  return (
    <>
      {typeof data.heartbeatMinutes === "number" ? <HeartbeatGroup minutes={data.heartbeatMinutes} offered={data.heartbeatIntervals} save={save} /> : null}
      {typeof data.acceptPeerMessages === "boolean" ? <PeerMessagesGroup accepts={data.acceptPeerMessages} save={save} /> : null}
      {data.autonomy ? <AutonomyGroup autonomy={data.autonomy} save={save} /> : null}
    </>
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

const rank = (level: MonoAutonomyLevel) => MONO_AUTONOMY_LEVELS.indexOf(level);

/**
 * The Mono's autonomy (see `mono::autonomy` on the desktop). Every level at or below the current one can be picked:
 * a device may only lower autonomy, so a higher level is shown but disabled and raised on the computer. The hard rules
 * are listed as text; nothing relaxes them.
 */
export function AutonomyGroup({ autonomy, save }: { autonomy: MonoAutonomy; save: RemoteSettingsProps["save"] }) {
  // The row being saved; the desktop's answer arrives as a new profile, which frees it.
  const [saving, setSaving] = useState<{ key: string; from: MonoAutonomy } | null>(null);
  const pending = saving && saving.from === autonomy ? saving.key : null;
  const labels = Object.fromEntries(autonomy.levels.map((level) => [level.id, level.label])) as Record<MonoAutonomyLevel, string>;
  const send = (key: string, change: AutonomyChange) => {
    setSaving({ key, from: autonomy });
    save({ autonomy: change }, { onFail: () => setSaving(null) });
  };
  const choices = (key: string, label: string, current: MonoAutonomyLevel, pick: (level: MonoAutonomyLevel) => void) => (
    <RadioGroup aria-label={label} className="flex flex-wrap gap-2 p-1.5">
      {MONO_AUTONOMY_LEVELS.map((level, index) => {
        const selected = level === current;
        const higher = rank(level) > rank(current);
        return (
          <button
            key={level}
            type="button"
            role="radio"
            aria-checked={selected}
            aria-label={`${label}: ${labels[level] ?? level}${higher ? " (raise it on the computer)" : ""}`}
            disabled={higher || pending === key}
            tabIndex={radioTabIndex(selected, index, true)}
            onClick={() => {
              if (!selected && !higher) pick(level);
            }}
            className={cn(
              "min-h-11 min-w-16 rounded-pill border border-stroke px-3 text-row hover:bg-selection disabled:opacity-40 pointer-fine:min-h-9",
              selected && "border-[var(--accent-color)] bg-selection font-medium",
            )}
          >
            {labels[level] ?? level}
          </button>
        );
      })}
    </RadioGroup>
  );
  return (
    <>
      <Group title="Autonomy">
        <div data-testid="mono-autonomy" className="flex flex-col gap-1 py-1">
          <div className="px-2 pt-1 text-row">Level</div>
          {choices("level", "Level", autonomy.level, (level) => send("level", { level }))}
          {autonomy.classes.map((entry) => (
            <div key={entry.id} className="border-t border-stroke pt-1">
              <div className="px-2 pt-1 text-row">{entry.label}</div>
              <div className="px-2 text-meta text-muted-text">{entry.hint}</div>
              {choices(`class:${entry.id}`, entry.label, entry.level, (level) => send(`class:${entry.id}`, { classes: { [entry.id]: level } }))}
            </div>
          ))}
          {autonomy.tasks.map((task) => (
            <div key={task.name} className="border-t border-stroke pt-1">
              <div className="px-2 pt-1 text-row">Task: {task.name}</div>
              {choices(`task:${task.name}`, `Task ${task.name}`, task.level, (level) =>
                send(`task:${task.name}`, { tasks: autonomy.tasks.map((t) => (t.name === task.name ? { name: t.name, level } : { name: t.name, level: t.level })) }),
              )}
            </div>
          ))}
        </div>
      </Group>
      <p className="-mt-2 px-1 text-meta text-muted-text">Observe reads and reports only. Propose asks you on a card before it changes anything. Act does it and reports. You can lower autonomy here; raise it on the computer.</p>
      <Group title="Hard rules">
        <ul data-testid="mono-hard-rules" className="flex flex-col gap-1 px-2 py-2">
          {autonomy.hardRules.map((rule) => (
            <li key={rule.id} className="text-row">
              {rule.title}
              <div className="text-meta text-muted-text">{rule.enforced}</div>
            </li>
          ))}
        </ul>
      </Group>
      <p className="-mt-2 px-1 text-meta text-muted-text">Always on, at every level. No setting relaxes them. The app asks first when it can see the action, but it catches explicit asks only, so a request spread over several steps can get past it: this is not a guarantee.</p>
    </>
  );
}

const TRUST_NOTE: Record<MonoBrowserStatus["trust"], string> = {
  "read-only": "Reads and navigates; never clicks, types or changes a page.",
  act: "Acts for you inside the task and asks before risky steps.",
  "full-auto": "Acts and approves risky steps itself, except payments and a few sensitive ones, which still ask.",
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
