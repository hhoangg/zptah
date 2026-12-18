// The context meter in the composer toolbar: a ring and a percentage that open a menu with the exact count, a bar with the
// point where the harness compacts, the 400K / 1M choice for this session (Claude Code only) and the two ways out of a
// long conversation: Compact now and New session with summary. Presentational: `SessionContextMeter` feeds it the data.
import { useId } from "react";
import { DropdownMenu as DropdownMenuPrimitive } from "radix-ui";
import type { CompactWindow } from "@monoptah/protocol";
import { cn } from "@/lib/utils";
import { Icon } from "@/ui/Icon";
import { Check, ChevronDown } from "@/ui/icons";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger } from "@/ui/dropdown-menu";
import { MENU_ITEM, MENU_ITEM_ATTR, MENU_ITEM_HIGHLIGHTED } from "@/ui/menuSurface";
import type { ContextMeterModel } from "./contextMeter";

const WINDOW_CHOICES: ReadonlyArray<{ value: CompactWindow; label: string; hint: string }> = [
  { value: "standard", label: "400K", hint: "Claude Code's own default on 1M models. Recommended." },
  { value: "full", label: "1M", hint: "Compact only near the model's whole window. Costs more per turn." },
];

export type MeterAction = "compact" | "handoff" | "window";

export interface ContextMeterMenuProps {
  meter: ContextMeterModel;
  /** Why Compact now cannot run, shown under it; `null` when it can. */
  compactReason: string | null;
  /** Why New session with summary cannot run; `null` when it can. */
  handoffReason: string | null;
  /**
   * Whether New session with summary is offered at all. `false` for a Mono's chat (the Chief too): the new session
   * would be a plain one without the Mono's soul, memory and checkpoint, so only Compact now stays. Default `true`.
   */
  showHandoff?: boolean;
  /** Why the window cannot be changed (a read-only device); `null` when it can. */
  windowReason: string | null;
  /** The action in flight: it disables the others. */
  pending: MeterAction | null;
  /** The menu opened or closed: the composer reads the desktop's reasons again when it opens. */
  onOpenChange?: (open: boolean) => void;
  onCompact: () => void;
  onHandoff: () => void;
  onPickWindow: (window: CompactWindow) => void;
}

const RADIUS = 7;
const CIRCUMFERENCE = 2 * Math.PI * RADIUS;

/** A ring that fills as the conversation nears its compact point. */
function Ring({ ratio, warn }: { ratio: number; warn: boolean }) {
  return (
    <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true" className="shrink-0" data-testid="context-ring">
      <circle cx="9" cy="9" r={RADIUS} fill="none" strokeWidth="2" className="stroke-content-a04" />
      <circle
        cx="9"
        cy="9"
        r={RADIUS}
        fill="none"
        strokeWidth="2"
        strokeLinecap="round"
        strokeDasharray={`${CIRCUMFERENCE * ratio} ${CIRCUMFERENCE}`}
        transform="rotate(-90 9 9)"
        className={warn ? "stroke-caution" : "stroke-content"}
      />
    </svg>
  );
}

/** A share of the bar as a CSS percentage with at most one decimal. */
const percentOf = (share: number): string => `${Math.round(share * 1000) / 10}%`;

/** A bar over the model's whole window, filled to what is used, with a tick where the harness compacts. */
export function ContextBar({ meter }: { meter: ContextMeterModel }) {
  return (
    <div
      role="meter"
      aria-label="Context used"
      aria-valuemin={0}
      aria-valuemax={meter.max}
      aria-valuenow={Math.min(meter.used, meter.max)}
      aria-valuetext={meter.detail}
      data-testid="context-bar"
      data-level={meter.level}
      className="relative h-2 w-full rounded-pill bg-fill"
    >
      <div className={cn("h-full rounded-pill", meter.level === "warn" ? "bg-caution" : "bg-content")} style={{ width: percentOf(meter.fill) }} data-testid="context-fill" />
      {meter.tick !== null ? (
        <div aria-hidden="true" data-testid="context-tick" className="absolute -top-1 h-4 w-0.5 rounded-pill bg-content-a72" style={{ left: percentOf(meter.tick) }} />
      ) : null}
    </div>
  );
}

export function ContextMeterMenu({ meter, compactReason, handoffReason, showHandoff = true, windowReason, pending, onOpenChange, onCompact, onHandoff, onPickWindow }: ContextMeterMenuProps) {
  const reasonId = useId();
  const warn = meter.level === "warn";
  return (
    <DropdownMenu onOpenChange={(open) => onOpenChange?.(open)}>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          aria-label={`Context: ${meter.detail}`}
          title={meter.detail}
          data-context-meter-trigger
          data-level={meter.level}
          className="flex min-h-11 shrink-0 items-center gap-1.5 rounded-pill bg-selection px-3 text-caption text-content pointer-fine:min-h-9 data-[state=open]:bg-fill"
        >
          <Ring ratio={meter.ratio} warn={warn} />
          <span className={cn("tabular-nums", warn && "text-caution")}>{meter.percent}%</span>
          <ChevronDown size={12} className="shrink-0 text-muted-text" />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top" align="start" className="w-80" aria-label="Context">
        <div className="space-y-2 px-3 pt-2 pb-2">
          <p className={cn("text-row font-medium", warn ? "text-caution" : "text-content")} data-testid="context-detail">
            {meter.detail}
          </p>
          <ContextBar meter={meter} />
          {meter.hint ? (
            <p className="text-caption text-muted-text" data-testid="context-hint">
              {meter.hint}
            </p>
          ) : null}
        </div>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          disabled={compactReason !== null || pending !== null}
          aria-describedby={compactReason ? `${reasonId}-compact` : undefined}
          onSelect={onCompact}
          data-testid="context-compact"
        >
          <Icon name="layers" size={16} className="shrink-0 text-muted-text" />
          <span className="min-w-0 flex-1">
            <span className="block font-medium">{pending === "compact" ? "Compacting…" : "Compact now"}</span>
            <span className="block text-caption text-muted-text">Summarize older messages to free space.</span>
          </span>
        </DropdownMenuItem>
        {compactReason ? (
          <p id={`${reasonId}-compact`} className="px-3 pb-1.5 text-caption text-muted-text" data-testid="context-compact-reason">
            {compactReason}
          </p>
        ) : null}
        {showHandoff ? (
          <>
          <DropdownMenuItem
            disabled={handoffReason !== null || pending !== null}
            aria-describedby={handoffReason ? `${reasonId}-handoff` : undefined}
            onSelect={onHandoff}
            data-testid="context-handoff"
          >
            <Icon name="compose" size={16} className="shrink-0 text-muted-text" />
            <span className="min-w-0 flex-1">
              <span className="block font-medium">{pending === "handoff" ? "Starting…" : "New session with summary"}</span>
              <span className="block text-caption text-muted-text">Same model, starts from a brief of this one.</span>
            </span>
          </DropdownMenuItem>
          {handoffReason ? (
            <p id={`${reasonId}-handoff`} className="px-3 pb-1.5 text-caption text-muted-text" data-testid="context-handoff-reason">
              {handoffReason}
            </p>
          ) : null}
          </>
        ) : null}
        {meter.window ? (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuLabel>Auto-compact this session at</DropdownMenuLabel>
            <DropdownMenuPrimitive.RadioGroup
              value={meter.window}
              onValueChange={(next) => {
                const choice = WINDOW_CHOICES.find((item) => item.value === next);
                if (choice && choice.value !== meter.window) onPickWindow(choice.value);
              }}
            >
              {WINDOW_CHOICES.map((choice) => (
                <DropdownMenuPrimitive.RadioItem
                  key={choice.value}
                  value={choice.value}
                  disabled={windowReason !== null || pending !== null}
                  {...MENU_ITEM_ATTR}
                  className={`flex min-h-11 cursor-default items-start gap-2.5 ${MENU_ITEM} px-3 py-2 outline-none select-none ${MENU_ITEM_HIGHLIGHTED} data-[disabled]:pointer-events-none data-[disabled]:opacity-40 pointer-fine:min-h-9`}
                >
                  <span className="min-w-0 flex-1">
                    <span className="block text-row font-medium text-content">{choice.label}</span>
                    <span className="mt-0.5 block text-caption text-muted-text">{choice.hint}</span>
                  </span>
                  <DropdownMenuPrimitive.ItemIndicator className="mt-1 shrink-0">
                    <Check size={14} />
                  </DropdownMenuPrimitive.ItemIndicator>
                </DropdownMenuPrimitive.RadioItem>
              ))}
            </DropdownMenuPrimitive.RadioGroup>
            <p className="px-3 pb-1.5 text-caption text-muted-text" data-testid="context-window-note">
              {windowReason ?? (meter.own ? "Set for this session. It applies from the next turn." : "The app's default. It applies from the next turn.")}
            </p>
          </>
        ) : null}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
