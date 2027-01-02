// The player of the file preview: a video or sound file, played from the decrypted bytes through a blob: URL
// (`media-src blob:` of the CSP). A format this browser cannot decode keeps its Download in the path line.
import { useState } from "react";
import { FileProblem } from "@/features/files/FileProblem";
import { useBlobUrl } from "./useMentionedFile";

export function MediaPlayer({ chunks, mime, name }: { chunks: Uint8Array[]; mime: string; name: string }) {
  const url = useBlobUrl(chunks as BlobPart[], mime);
  const [failed, setFailed] = useState(false);
  if (failed) {
    return (
      <div data-testid="preview-media-error" className="min-h-0 flex-1 overflow-auto">
        <FileProblem title="This browser cannot play this file">Download it to open it in another app.</FileProblem>
      </div>
    );
  }
  return (
    <div className="flex min-h-0 flex-1 items-center justify-center" data-testid="preview-media">
      {mime.startsWith("video/") ? (
        // playsInline: iOS would otherwise take the whole screen on play.
        <video className="max-h-full max-w-full" src={url} controls playsInline preload="metadata" aria-label={name} onError={() => setFailed(true)} />
      ) : (
        <audio className="w-full" src={url} controls preload="metadata" aria-label={name} onError={() => setFailed(true)} />
      )}
    </div>
  );
}
