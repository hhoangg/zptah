import type { ConversationState } from "@/data";
import { sendErrorMessage } from "@/features/composer/sendErrors";
import { Button } from "@/ui/button";
import { Notice } from "@/ui/Notice";

/** The desktop dropped a message of this device that this page no longer knows, so there is no "Not sent" turn to show. */
export function UnsentNotice({ unsent, onDismiss }: { unsent: ConversationState["unsentNotice"]; onDismiss: () => void }) {
  if (!unsent) return null;
  return (
    <div className="px-4 pb-2" data-testid="unsent-notice">
      <Notice variant="error" title="A message you sent from this device did not go out.">
        <p>{sendErrorMessage(unsent.code)}</p>
        <Button type="button" variant="link" size="sm" className="px-0" onClick={onDismiss}>
          Dismiss
        </Button>
      </Notice>
    </div>
  );
}
