// The small "Beta" pill that marks a feature still settling (Workflows, the Chief). One component so every surface
// carries the same label and look; it sits beside the name, never inside the heading, so the heading keeps its name.
import { cn } from "@/lib/utils";

export function BetaBadge({ className }: { className?: string }) {
  return (
    <span data-testid="beta-badge" className={cn("shrink-0 rounded-pill border border-stroke px-1.5 text-micro font-medium text-muted-text", className)}>
      Beta
    </span>
  );
}
