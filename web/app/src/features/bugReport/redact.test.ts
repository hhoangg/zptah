import { describe, expect, it } from "vitest";
import { redact } from "./redact";
import vectors from "./redaction-vectors.json";

// Fake credentials, assembled so no realistic token sits in the source (GitHub push protection).
const TOKEN = ["ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8"].join("");

describe("redact (same vectors as the Rust scrub)", () => {
  it("hides a token wherever it sits", () => {
    const out = redact(`clone failed https://ada:${TOKEN}@github.com/x/y\nAuthorization: Bearer ${TOKEN}\nmy token is ${TOKEN}`);
    expect(out).not.toContain(TOKEN);
    expect(out).not.toContain("a1B2c3D4");
    expect(out).toContain("github.com/x/y");
  });

  it("hides the home folder and e-mail addresses", () => {
    const out = redact("ERROR cannot read /Users/ada/Code/secret-client/app.rs\nsigned in as ada@example.com");
    expect(out).toContain("~/Code/secret-client/app.rs");
    expect(out).not.toContain("/Users/ada");
    expect(out).not.toContain("ada@example.com");
  });

  it("hides secret values in JSON, assignments and URL queries", () => {
    const out = redact('{"password": "hunter2"} API_KEY=abc123 GET /pair?ticket=xyz789&x=1');
    expect(out).not.toMatch(/hunter2|abc123|xyz789/);
    expect(out).toContain("x=1");
  });

  it("leaves ordinary text alone", () => {
    expect(redact("TypeError: x is undefined at render")).toBe("TypeError: x is undefined at render");
  });
});

describe("redact on the vectors shared with the Rust scrub", () => {
  for (const vector of vectors.vectors) {
    it(vector.name, () => {
      const input = vector.input.replaceAll("{TOKEN}", TOKEN);
      const out = redact(input);
      for (const text of vector.present ?? []) expect(out).toContain(text);
      for (const text of vector.absent ?? []) expect(out).not.toContain(text.replaceAll("{TOKEN}", TOKEN));
      if ("unchanged" in vector && vector.unchanged) expect(out).toBe(input);
    });
  }
});
