import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MessageQueue as Queue } from "@monoptah/protocol";
import { MessageQueue, QUEUE_NOTICES } from "./MessageQueue";

const link = vi.hoisted(() => ({
  queue: null as unknown,
  supported: true,
  permission: "control",
  calls: [] as [string, unknown][],
  outcome: "done",
}));

vi.mock("@/data", () => ({
  useMessageQueue: () => link.queue,
  useLinkMutation: (method: string) => ({
    mutateAsync: async (params: unknown) => {
      link.calls.push([method, params]);
      return { sessionId: "s1", outcome: link.outcome };
    },
  }),
}));
vi.mock("@/link", () => ({ useLinkState: (select: (state: unknown) => unknown) => select({ permission: link.permission, status: "ready" }) }));
vi.mock("@/version", () => ({ useCapability: () => link.supported }));

const item = (patch: Partial<Queue["items"][number]> = {}) => ({ id: "m1", version: "v1", text: "Run the tests", canEdit: true, canRemove: true, canSend: true, ...patch });
const show = (items: Queue["items"], readOnly = false) => {
  link.queue = { paused: false, items };
  return render(<MessageQueue sessionId="s1" readOnly={readOnly} />);
};

describe("MessageQueue", () => {
  beforeEach(() => Object.assign(link, { supported: true, permission: "control", calls: [], outcome: "done", queue: null }));

  it("shows nothing on a desktop without the capability", () => {
    link.supported = false;
    const { container } = show([item()]);
    expect(container).toBeEmptyDOMElement();
  });

  it("lists file names and offers no change to a read-only device", () => {
    show([item({ attachments: [{ name: "photo.png", kind: "image" }] })], true);
    expect(screen.getByText("Run the tests")).toBeInTheDocument();
    expect(screen.getByText("photo.png")).toBeInTheDocument();
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("offers only what the desktop allows", () => {
    show([item({ canEdit: false, canSend: false, failed: true })]);
    expect(screen.getByRole("button", { name: "Remove waiting message" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Send now" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Edit waiting message" })).not.toBeInTheDocument();
  });

  it("sends a change with the version it showed and says why it did nothing", async () => {
    link.outcome = "alreadySent";
    show([item()]);
    await userEvent.click(screen.getByRole("button", { name: "Send now" }));
    expect(link.calls).toEqual([["conversation.waitingSend", { conversationId: "s1", messageId: "m1", version: "v1" }]]);
    expect(screen.getByRole("alert")).toHaveTextContent(QUEUE_NOTICES.alreadySent);
  });

  it("keeps the draft and replaces newer words only after showing them", async () => {
    const view = show([item()]);
    await userEvent.click(screen.getByRole("button", { name: "Edit waiting message" }));
    const box = screen.getByRole("textbox");
    await userEvent.clear(box);
    await userEvent.type(box, "Run all tests");
    link.queue = { paused: false, items: [item({ version: "v2", text: "Run the web tests" })] };
    view.rerender(<MessageQueue sessionId="s1" readOnly={false} />);
    expect(screen.getByRole("textbox")).toHaveValue("Run all tests");
    expect(screen.getByText("Now on the computer: Run the web tests")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Replace" }));
    expect(link.calls).toEqual([["conversation.waitingEdit", { conversationId: "s1", messageId: "m1", version: "v2", text: "Run all tests" }]]);
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
  });
});
