// The pixel zig-zag the desktop draws between two Mono replies that follow each other in one turn
// (crates/zptah-conversation/src/transcript/mono_divider.rs): a 144 x 18 canvas on the 3px dither grid, six sharp teeth,
// inked at a 0.75 tone. The drawing is decorative; the wrapper is the separator that screen readers announce.
import { CELL, cells, center, inked } from "@/features/visuals/dither";

const WIDTH = 144;
const HEIGHT = 18;
const COLS = WIDTH / CELL;
const ROWS = HEIGHT / CELL;
const PERIOD = 24;
const TONE = 0.75;

/** The zig-zag as one SVG path of 3px cell runs. */
export function monoDividerPath(): string {
  const paths = cells(COLS, ROWS, (col, row) => {
    const [x, y] = center(col, row);
    const tooth = Math.abs((x / PERIOD - Math.floor(x / PERIOD)) * 2 - 1);
    const line = CELL + tooth * (HEIGHT - 2 * CELL);
    return Math.abs(y - line) <= CELL && inked(col, row, TONE) ? "ink" : null;
  });
  return paths.get("ink") ?? "";
}

const PATH = monoDividerPath();

/** Marks where a new Mono message starts. Sits between two replies: the reply above supplies 4px below, this adds 8px (12px above the drawing, as on the desktop), and the next reply 12px above. */
export function MonoReplyDivider() {
  return (
    <div role="separator" aria-label="New message" data-testid="mono-reply-divider" className="px-5 pt-2 text-[color:var(--content-a40)]">
      <svg aria-hidden="true" focusable="false" viewBox={`0 0 ${WIDTH} ${HEIGHT}`} width={WIDTH} height={HEIGHT} shapeRendering="crispEdges" className="block h-auto max-w-full">
        <path d={PATH} fill="currentColor" />
      </svg>
    </div>
  );
}
