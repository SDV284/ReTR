import { beforeEach, describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { Toasts } from "./Toasts";
import { useUiStore } from "../../store/ui";

beforeEach(() => {
  useUiStore.setState({ toasts: [] });
});

describe("Toasts", () => {
  it("renders non-interactive container with selectable text and explicit close button", () => {
    useUiStore.getState().pushToast("error", "HTTP 401: unauthorized");
    const { container } = render(<Toasts />);
    const root = container.querySelector(".toasts");
    expect(root).not.toBeNull();
    expect(root?.tagName).not.toBe("BUTTON");
    expect(screen.getByText("HTTP 401: unauthorized")).toBeInTheDocument();
    expect(container.querySelector(".toast")?.tagName).toBe("DIV");
    fireEvent.click(screen.getByLabelText("Закрыть уведомление"));
    expect(useUiStore.getState().toasts).toHaveLength(0);
  });
});
