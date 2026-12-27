// What the user reads when the desktop refuses or fails a send. `code` is the additive `code` of the desktop
// failure (protocol `DesktopErrorCode`), kept by the data layer as the `error` of a "Not sent" turn.
// An unknown code (or a transport error text) gets the generic line, never the raw code.
export const SEND_FAILED_MESSAGE = "The message could not be sent. Try again.";

const MESSAGES: Readonly<Record<string, string>> = {
  starting: "The cloud instance is still starting. Try again in a moment.",
  auto_stopping: "The cloud instance is stopping to save cost. Wait until it stops, then send again to wake it.",
  busy: "The desktop is busy with another request. Try again in a moment.",
  read_only: "This device can only read on this desktop. Use a device with control access to send.",
  not_selected: "This project is not shared with this device. Choose it in the desktop's Web app settings.",
  path_denied: "This device is not allowed to use that path.",
  wake_required: "The cloud instance is stopped. Confirm the wake-up to send this message.",
  instance_busy: "The cloud instance is busy. Try again in a moment.",
  forbidden: "This device is not allowed to send here.",
  revoked: "This device was removed from the desktop.",
  disabled: "Sending from the web is turned off on the desktop.",
  too_large: "The message is too large to send.",
  unsupported: "Update zptah on your desktop to send this.",
  unsupported_target: "This session cannot be sent to from the web.",
  not_pending: "This request is no longer waiting.",
  needs_desktop: "Answer this one on the desktop. It cannot be allowed once from here.",
  not_found: "That could not be found on your desktop.",
  fresh_required: "Confirm with your passkey first, then try again.",
  reauth_required: "That code expired or was used up. Ask for a new one.",
  reauth_failed: "That code is not right.",
  repository_changed: "The repository changed on your desktop. Check the Git status and try again.",
  commit_already_made: "That commit was already made. Check the Git status on your desktop.",
  in_progress: "Your desktop is still working on this. Try again in a moment.",
  // Not desktop codes: the `reason` of the `unsent` field (a wake-send that was dropped after it was accepted).
  wake_failed: "Waking the cloud instance failed, so this message was not sent. The instance may be running and cost money.",
  not_loaded: "The cloud instance is running and costs money, but its conversation did not load, so this message was not sent.",
  wake_unfinished: "The cloud instance took too long to wake up, so this message was not sent. It may still start and cost money.",
  attachments_lost: "The files of this message are no longer here. Write it again and attach them again.",
  nothing_to_retry: "There is nothing to send again.",
};

/** The message for a send failure code; the generic line when the code is not known. */
export function sendErrorMessage(code: string | undefined): string {
  return (code && Object.hasOwn(MESSAGES, code) ? MESSAGES[code] : undefined) ?? SEND_FAILED_MESSAGE;
}
