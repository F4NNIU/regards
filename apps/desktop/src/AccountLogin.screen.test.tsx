// @vitest-environment jsdom
// Settings › Accounts › Details › Sign-in rendered: the saved password is
// kept for its own servers, and asked for again for any other.
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: () => Promise.resolve(null) }));
const { AccountLogin } = await import("./AccountLogin");

const account = {
  id: "a1",
  display_name: "Sam",
  email: "sam@example.test",
  username: "sam@example.test",
  imap: { host: "imap.example.test", port: 993, security: "tls" as const },
  smtp: { host: "smtp.example.test", port: 465, security: "tls" as const },
  imap_capabilities: [],
  created_at: 0,
};
afterEach(cleanup);

describe("changing an account's servers", () => {
  it("needs the password again for a server that never had it", () => {
    render(<AccountLogin account={account} />);
    fireEvent.click(screen.getByRole("button", { name: "Edit servers…" }));
    const [imap, smtp] = screen.getAllByRole("textbox", { name: "Server" });
    const save = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
    expect(save.disabled).toBe(false);
    for (const field of [imap, smtp]) {
      const before = (field as HTMLInputElement).value;
      fireEvent.change(field, { target: { value: "mail.elsewhere.test" } });
      expect(save.disabled).toBe(true);
      expect(screen.getByText(/^Enter it again/)).toBeTruthy();
      fireEvent.change(field, { target: { value: before.toUpperCase() } });
      expect(save.disabled).toBe(false);
    }
    // The outgoing server left empty is the incoming one.
    fireEvent.change(smtp, { target: { value: "" } });
    expect(save.disabled).toBe(false);
    fireEvent.change(imap, { target: { value: "mail.elsewhere.test" } });
    fireEvent.change(screen.getByPlaceholderText("The password for sam@example.test"), { target: { value: "secret" } });
    expect(save.disabled).toBe(false);
  });
});
