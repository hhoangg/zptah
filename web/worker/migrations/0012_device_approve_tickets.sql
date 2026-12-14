-- 0012_device_approve_tickets: single-use tickets with which a confirmed web device approves or denies a pending
-- device of the same desktop (security.md "Approving a device from the web"). A `confirm` ticket exists only after a
-- fresh passkey re-auth (60 s); a `deny` ticket needs the signed-in session. Same shape as `mono_reset_tickets`, in a
-- table of its own so a reset or browser ticket never approves a device, with the approving device (`device_id`),
-- the pending device (`target_device_id`) and the decision the ticket is bound to. Only the SHA-256 of the ticket is
-- stored. A ticket lives 60 seconds; the desktop consumes it (`used_at`) through
-- `POST /api/desktop/grants/:deviceId/approve-ticket`. Expired rows are removed by the daily cleanup. Forward-only.

CREATE TABLE `device_approve_tickets` (
  `token_hash` text PRIMARY KEY NOT NULL,
  `user_id` text NOT NULL,
  `desktop_id` text NOT NULL,
  `device_id` text NOT NULL,
  `target_device_id` text NOT NULL,
  `decision` text NOT NULL,
  `created_at` integer NOT NULL,
  `expires_at` integer NOT NULL,
  `used_at` integer,
  FOREIGN KEY (`user_id`) REFERENCES `users`(`id`) ON UPDATE no action ON DELETE cascade,
  FOREIGN KEY (`desktop_id`) REFERENCES `desktops`(`id`) ON UPDATE no action ON DELETE cascade,
  FOREIGN KEY (`device_id`) REFERENCES `devices`(`id`) ON UPDATE no action ON DELETE cascade,
  FOREIGN KEY (`target_device_id`) REFERENCES `devices`(`id`) ON UPDATE no action ON DELETE cascade,
  CHECK (`decision` IN ('confirm', 'deny'))
);

CREATE INDEX `device_approve_tickets_user_id_idx` ON `device_approve_tickets` (`user_id`);
CREATE INDEX `device_approve_tickets_desktop_id_idx` ON `device_approve_tickets` (`desktop_id`);
CREATE INDEX `device_approve_tickets_device_id_idx` ON `device_approve_tickets` (`device_id`);
CREATE INDEX `device_approve_tickets_target_device_id_idx` ON `device_approve_tickets` (`target_device_id`);
CREATE INDEX `device_approve_tickets_expires_at_idx` ON `device_approve_tickets` (`expires_at`);
