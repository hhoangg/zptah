// The files of the user's own message: a small picture for an image, the name for the others. The desktop sends
// names and kinds with the message (`files`) and answers `conversation.attachment` with a scaled-down JPEG. It finds
// the file from the message itself: the web never knows or sends a path.
import { useQuery } from "@tanstack/react-query";
import { LINK_QUERY_DEFAULTS } from "@/data";
import { getLinkConnection, useLinkDesktopId } from "@/link";
import { useCapability } from "@/version";
import { useTranscriptActions } from "./context";
import type { MessageFile, UserItem } from "./turnItems";

/** The box of a thumbnail, and the pixels asked for (sharp on a 3x screen). */
const THUMBNAIL_PX = 96;
const THUMBNAIL_PIXELS = 288;
const BASE64 = /^[A-Za-z0-9+/]*={0,2}$/;
/** Codes of a desktop that will not answer differently next time: the name is shown without a picture. */
const FINAL_CODES = new Set(["not_found", "too_large", "not_selected", "unsupported", "unsupported_target"]);

interface Place {
  conversationId: string;
  turnId: string;
  item: UserItem;
  index: number;
}

function Thumbnail({ conversationId, turnId, item, index, file }: Place & { file: MessageFile }) {
  const desktopId = useLinkDesktopId();
  const picture = useQuery<string | null>({
    ...LINK_QUERY_DEFAULTS,
    // Ids are positions: after a Mono reset another message can have the same one, so its time and the name count too.
    queryKey: ["link", desktopId, "conversation.attachment", conversationId, turnId, item.id, index, item.at ?? null, file.name],
    queryFn: async ({ signal }) => {
      try {
        const params = { conversationId, turnId, itemId: item.id, index, maxSide: THUMBNAIL_PIXELS };
        const result = await getLinkConnection(desktopId).request("conversation.attachment", params, { signal });
        // The rows moved while the call was on its way (the desktop loaded older ones): not this file's picture.
        if (result.name !== file.name) return null;
        return result.mime === "image/jpeg" && BASE64.test(result.data) ? `data:image/jpeg;base64,${result.data}` : null;
      } catch (error) {
        const code = (error as { code?: unknown } | null)?.code;
        if (typeof code === "string" && FINAL_CODES.has(code)) return null;
        throw error;
      }
    },
  });
  if (picture.isPending) return <span aria-hidden="true" data-testid="attachment-pending" className="block rounded-[8px] bg-fill" style={{ width: THUMBNAIL_PX, height: THUMBNAIL_PX }} />;
  if (!picture.data) return null;
  return <img src={picture.data} alt="" width={THUMBNAIL_PX} height={THUMBNAIL_PX} draggable={false} data-testid="attachment-thumbnail" className="block rounded-[8px] object-cover" style={{ width: THUMBNAIL_PX, height: THUMBNAIL_PX }} />;
}

export function MessageFiles({ files, item, turnId }: { files: MessageFile[]; item: UserItem; turnId: string }) {
  const { conversationId } = useTranscriptActions();
  const pictures = useCapability("messageAttachments");
  return (
    <ul aria-label="Attachments" className="mb-1 flex flex-wrap gap-2 text-meta text-muted-text">
      {files.map((file, index) => (
        <li key={index} className="min-w-0 max-w-full">
          {pictures && conversationId && file.kind === "image" ? <Thumbnail conversationId={conversationId} turnId={turnId} item={item} index={index} file={file} /> : null}
          <span className="block truncate" style={file.kind === "image" ? { maxWidth: THUMBNAIL_PX * 2 } : undefined} title={file.name}>
            {file.name}
          </span>
        </li>
      ))}
    </ul>
  );
}
