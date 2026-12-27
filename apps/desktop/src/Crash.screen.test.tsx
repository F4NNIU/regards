// @vitest-environment jsdom
// A part of the window that fails to draw says so, alone, and can be drawn again.
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Crash } from "./Crash";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it("leaves the rest of the window as it was", () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  let broken = true;
  const Message = () => {
    if (broken) throw new Error("no such date");
    return <p>The message</p>;
  };
  render(
    <>
      <p>The list</p>
      <Crash title="This message can't be shown.">
        <Message />
      </Crash>
    </>,
  );
  expect(screen.getByText("The list")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("This message can't be shown.");
  expect(screen.getByRole("alert").textContent).toContain("no such date");
  broken = false;
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(screen.getByText("The message")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});
