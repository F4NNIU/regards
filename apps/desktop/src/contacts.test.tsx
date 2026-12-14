// @vitest-environment jsdom
// Contacts from the person's CardDAV server, as the app asks for them: the
// login as typed, and avatars' photos asked in one batch, only once a
// contacts server is connected.
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const { discoverContacts, refreshPhotos, useContactPhoto } = await import("./contacts");

function Photo({ address }: { address: string }) {
  const photo = useContactPhoto(address);
  return <span data-address={address}>{photo ?? "none"}</span>;
}

beforeEach(() => {
  invoke.mockReset();
});
afterEach(cleanup);

describe("a contacts server's login", () => {
  it("goes as typed, trimmed; what is left empty is the account's", async () => {
    invoke.mockResolvedValueOnce({ url: "https://dav.example.org/", books: [] });
    await discoverContacts({ accountId: "a1", url: " dav.example.org ", username: " ", password: "", mailPassword: true });
    expect(invoke).toHaveBeenLastCalledWith("contacts_discover", {
      accountId: "a1",
      url: "dav.example.org",
      username: null,
      password: null,
      mailPassword: true,
    });
  });
});

describe("photos on avatars", () => {
  it("are not asked for while no contacts server is connected", async () => {
    invoke.mockResolvedValueOnce({ sources: [] });
    await refreshPhotos();
    render(<Photo address="lena@example.test" />);
    await new Promise((done) => setTimeout(done, 60));
    expect(invoke.mock.calls.map((call) => call[0])).toEqual(["contacts_status"]);
  });

  it("are asked for together once one is, and shown", async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === "contacts_status") return { sources: [{ account_id: "a1" }] };
      if (command === "contacts_photos") return { photos: [{ address: "lena@example.test", media_type: "image/png", data: "iVBO" }] };
      throw new Error(command);
    });
    await refreshPhotos();
    const page = render(
      <>
        <Photo address="Lena@Example.test" />
        <Photo address="sam@example.test" />
      </>,
    );
    await waitFor(() => expect(page.container.textContent).toContain("data:image/png;base64,iVBO"));
    const asked = invoke.mock.calls.filter((call) => call[0] === "contacts_photos");
    expect(asked).toEqual([["contacts_photos", { addresses: ["lena@example.test", "sam@example.test"] }]]);
    expect(page.container.querySelector('[data-address="sam@example.test"]')?.textContent).toBe("none");
  });
});
