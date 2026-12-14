// `/d/:desktopId/report-bug`: "Report a bug". One redacted report, shown in full before it goes anywhere, and two
// destinations: a prefilled GitHub issue (public, so the screen says so and nothing is sent until the person submits
// it there) or the chat of one of this desktop's Monos, where the report is put in the composer for the person to
// read and send. A report is never sent for them.
import { useNavigate } from "@tanstack/react-router";
import { useId, useMemo, useState } from "react";
import { useCatalog } from "@/data";
import { useDesktop } from "@/features/desktops/api";
import { monoConversationId } from "@/features/monos/MonoScreen";
import { writeChatDraft } from "@/features/composer/chatDraft";
import { Button } from "@/ui/button";
import { Checkbox } from "@/ui/Checkbox";
import { Notice } from "@/ui/Notice";
import { Radio } from "@/ui/Radio";
import { toast } from "@/ui/sonner";
import { recentLogText } from "./consoleLog";
import { PUBLIC_WARNING, buildReport } from "./report";
import { lastScreen } from "./screen";

export function BugReportScreen({ desktopId }: { desktopId: string }) {
  const navigate = useNavigate();
  const descriptionId = useId();
  const monos = useCatalog().data?.monos ?? [];
  const desktop = useDesktop(desktopId).data;
  const [description, setDescription] = useState("");
  const [includeLogs, setIncludeLogs] = useState(true);
  const [picked, setPicked] = useState<string | null>(null);
  const monoId = picked ?? monos[0]?.id ?? null;

  const report = useMemo(
    () =>
      buildReport({
        description,
        desktopVersion: desktop?.appVersion ?? null,
        screen: lastScreen(),
        userAgent: navigator.userAgent,
        logs: includeLogs ? recentLogText() : "",
      }),
    [description, desktop?.appVersion, includeLogs],
  );

  const openGithub = () => {
    void navigator.clipboard?.writeText(report.markdown).catch(() => {});
    window.open(report.githubUrl, "_blank", "noopener,noreferrer");
  };

  const sendToMono = () => {
    if (!monoId) return;
    writeChatDraft(desktopId, monoConversationId(monoId), report.monoMessage);
    toast("Report added to the message box. Read it, then send.");
    void navigate({ to: "/d/$desktopId/monos/$monoId", params: { desktopId, monoId } });
  };

  return (
    <div data-testid="bug-report-screen" className="flex flex-col gap-4">
      <div className="flex flex-col gap-1.5">
        <label htmlFor={descriptionId} className="text-label font-medium text-content">
          What went wrong
        </label>
        <textarea
          id={descriptionId}
          value={description}
          onChange={(event) => setDescription(event.target.value)}
          rows={5}
          placeholder="What did you do, what happened, what did you expect?"
          className="min-h-28 w-full rounded-row border border-stroke bg-fill px-4 py-2 text-row text-content placeholder:text-muted-text"
        />
      </div>
      <Checkbox
        checked={includeLogs}
        onChange={(event) => setIncludeLogs(event.target.checked)}
        label="Include recent errors from this tab (tokens, e-mail addresses and file paths are removed)"
      />
      <div className="flex flex-col gap-1.5">
        <p className="m-0 text-label font-medium text-content">What will be sent</p>
        <pre data-testid="bug-report-preview" className="m-0 max-h-64 overflow-auto rounded-row border border-stroke bg-fill p-3 text-caption wrap-anywhere whitespace-pre-wrap text-content">
          {report.markdown}
        </pre>
      </div>
      {monos.length > 0 ? (
        <fieldset className="m-0 flex flex-col gap-1 border-0 p-0">
          <legend className="mb-1 p-0 text-label font-medium text-content">Mono to send it to</legend>
          {monos.map((mono) => (
            <label key={mono.id} className="flex min-h-11 cursor-pointer items-center gap-3 text-body text-content">
              <Radio name="bug-report-mono" checked={monoId === mono.id} onChange={() => setPicked(mono.id)} />
              {mono.name}
            </label>
          ))}
        </fieldset>
      ) : null}
      <Notice variant="info" title="GitHub is public">
        {PUBLIC_WARNING}
      </Notice>
      <div className="flex flex-wrap justify-end gap-2">
        <Button variant="outline" onClick={openGithub}>
          Open GitHub issue
        </Button>
        <Button onClick={sendToMono} disabled={!monoId}>
          Send to Mono
        </Button>
      </div>
    </div>
  );
}
