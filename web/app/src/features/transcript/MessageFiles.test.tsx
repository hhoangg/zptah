import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { TranscriptActionsContext } from "./context";
import { TranscriptTurn } from "./TranscriptTurn";
import { readItem } from "./turnItems";

const link = vi.hoisted(() => ({ request: vi.fn(), capable: true }));
vi.mock(import("@/version"), async (original) => ({ ...(await original()), useCapability: () => link.capable }));
vi.mock(import("@/link"), async (original) => ({ ...(await original()), useLinkDesktopId: () => "desk", getLinkConnection: () => ({ request: link.request }) as never }));

const FILES = [
  { name: "shot.png", kind: "image" },
  { name: "notes.pdf", kind: "file" },
];

function show(files: unknown = FILES) {
  const turn = { id: "t4", items: [{ type: "user", id: "r5", text: "Look", at: 1, attachments: 2, files }] };
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <TranscriptActionsContext value={{ conversationId: "mono:m1" }}>
        <TranscriptTurn turn={turn} />
      </TranscriptActionsContext>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  link.capable = true;
  link.request.mockReset().mockResolvedValue({ name: "shot.png", mime: "image/jpeg", encoding: "base64", width: 2, height: 1, data: "AAAA" });
});

describe("the files of a user message", () => {
  it("shows the names and a thumbnail of the picture, in place of the count", async () => {
    show();
    expect(await screen.findByTestId("attachment-thumbnail")).toHaveAttribute("src", "data:image/jpeg;base64,AAAA");
    expect(screen.getByText("shot.png")).toBeInTheDocument();
    expect(screen.getByText("notes.pdf")).toBeInTheDocument();
    expect(screen.queryByText("2 attachments")).toBeNull();
    // Only the picture is asked for, by its place in the message.
    expect(link.request).toHaveBeenCalledTimes(1);
    expect(link.request.mock.calls[0]?.slice(0, 2)).toEqual(["conversation.attachment", { conversationId: "mono:m1", turnId: "t4", itemId: "r5", index: 0, maxSide: 288 }]);
  });

  it("keeps the name when the desktop refuses the picture", async () => {
    link.request.mockRejectedValue(Object.assign(new Error("gone"), { code: "not_found" }));
    show();
    await waitFor(() => expect(screen.queryByTestId("attachment-pending")).toBeNull());
    expect(screen.queryByTestId("attachment-thumbnail")).toBeNull();
    expect(screen.getByText("shot.png")).toBeInTheDocument();
  });

  it("shows no picture when the answer is for another file", async () => {
    link.request.mockResolvedValue({ name: "other.png", mime: "image/jpeg", encoding: "base64", width: 2, height: 1, data: "AAAA" });
    show();
    await waitFor(() => expect(screen.queryByTestId("attachment-pending")).toBeNull());
    expect(screen.queryByTestId("attachment-thumbnail")).toBeNull();
  });

  it("asks for nothing without the capability", () => {
    link.capable = false;
    show();
    expect(screen.getByText("shot.png")).toBeInTheDocument();
    expect(link.request).not.toHaveBeenCalled();
  });

  it("shows the count when the desktop sends no names or malformed ones", () => {
    show([{ name: 3 }]);
    expect(screen.getByText("2 attachments")).toBeInTheDocument();
    expect(readItem({ type: "user", id: "r1", text: "", attachments: 1, files: [{ name: "a", kind: "folder" }] })).not.toHaveProperty("files");
  });
});
