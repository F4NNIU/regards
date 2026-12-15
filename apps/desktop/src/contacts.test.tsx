// @vitest-environment jsdom
// Contacts from the person's CardDAV server, as the app asks for them: the
// login as typed, and avatars' photos asked in one batch, only once a
// contacts server is connected.
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const {
  discoverContacts,
  importContacts,
  refreshPhotos,
  useContactPhoto,
  useKnownContact,
} = await import("./contacts");

function Photo({ address }: { address: string }) {
  const photo = useContactPhoto(address);
  return <span data-address={address}>{photo ?? "none"}</span>;
}

// Whether the address is in the person's contacts: "known", "stranger", or "?" before an answer.
function Known({ address }: { address: string }) {
  const known = useKnownContact(address);
  return (
    <span data-known={address}>
      {known === null ? "?" : known ? "known" : "stranger"}
    </span>
  );
}

beforeEach(() => {
  invoke.mockReset();
});
afterEach(cleanup);

describe("a contacts server's login", () => {
  it("goes as typed, trimmed; what is left empty is the account's", async () => {
    invoke.mockResolvedValueOnce({
      url: "https://dav.example.org/",
      books: [],
    });
    await discoverContacts({
      accountId: "a1",
      url: " dav.example.org ",
      username: " ",
      password: "",
      mailPassword: true,
    });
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
    expect(invoke.mock.calls.map((call) => call[0])).toEqual([
      "contacts_status",
    ]);
  });

  it("are asked for together once one is, and shown", async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === "contacts_status")
        return { sources: [{ account_id: "a1" }] };
      if (command === "contacts_photos")
        return {
          photos: [
            {
              address: "lena@example.test",
              media_type: "image/png",
              data: "iVBO",
            },
          ],
          known: ["lena@example.test"],
        };
      throw new Error(command);
    });
    await refreshPhotos();
    const page = render(
      <>
        <Photo address="Lena@Example.test" />
        <Photo address="sam@example.test" />
        <Known address="lena@example.test" />
        <Known address="sam@example.test" />
      </>,
    );
    await waitFor(() =>
      expect(page.container.textContent).toContain(
        "data:image/png;base64,iVBO",
      ),
    );
    const asked = invoke.mock.calls.filter(
      (call) => call[0] === "contacts_photos",
    );
    expect(asked).toEqual([
      [
        "contacts_photos",
        { addresses: ["lena@example.test", "sam@example.test"] },
      ],
    ]);
    expect(
      page.container.querySelector('[data-address="sam@example.test"]')
        ?.textContent,
    ).toBe("none");
    // The same answer says who is in the contacts at all: the list greys the others.
    expect(
      page.container.querySelector('[data-known="lena@example.test"]')
        ?.textContent,
    ).toBe("known");
    expect(
      page.container.querySelector('[data-known="sam@example.test"]')
        ?.textContent,
    ).toBe("stranger");
  });

  it("leave who is known open while no contacts server is connected", async () => {
    invoke.mockResolvedValueOnce({ sources: [] });
    await refreshPhotos();
    const page = render(<Known address="lena@example.test" />);
    await new Promise((done) => setTimeout(done, 60));
    expect(page.container.textContent).toBe("?");
  });
});

describe("a .vcf file", () => {
  it("is picked and imported for its account, or nothing when the dialog is cancelled", async () => {
    invoke.mockResolvedValueOnce(null);
    expect(await importContacts("a1")).toBeNull();
    expect(invoke).toHaveBeenLastCalledWith("contacts_import", {
      accountId: "a1",
    });
  });

  it("turns photos on by itself, without a server", async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === "contacts_status") {
        return {
          sources: [],
          imported: [
            {
              account_id: "a1",
              url: "file:contacts.vcf",
              count: 1,
              imported_at: 1,
            },
          ],
        };
      }
      if (command === "contacts_photos") return { photos: [] };
      throw new Error(command);
    });
    await refreshPhotos();
    render(<Photo address="zoe@example.test" />);
    await waitFor(() =>
      expect(
        invoke.mock.calls.some((call) => call[0] === "contacts_photos"),
      ).toBe(true),
    );
  });
});
