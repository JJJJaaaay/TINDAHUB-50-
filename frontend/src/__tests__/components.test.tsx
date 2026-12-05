import { describe, expect, it, vi, beforeEach } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { DataTable } from "@/components/DataTable";
import { toColumns } from "@/components/ListPage";
import { Badge, Pagination } from "@/components/ui";
import { Login } from "@/pages/Auth";
import { fireEvent } from "@testing-library/react";
import { useAuth } from "@/store/auth";


describe("DataTable", () => {
  it("renders rows and column headers", () => {
    const cols = toColumns([{ key: "name", label: "Name" }, { key: "qty", label: "Qty", align: "right" }]);
    render(<DataTable columns={cols} data={[{ name: "Phone Case", qty: 3 }, { name: "Desk Lamp", qty: 7 }]} caption="Products" />);
    expect(screen.getByText("Phone Case")).toBeInTheDocument();
    expect(screen.getByRole("columnheader", { name: "Qty" })).toBeInTheDocument();
    expect(screen.getAllByRole("row")).toHaveLength(3);
  });
});

describe("ui", () => {
  it("shows status badges with readable text", () => {
    render(<Badge>partially_shipped</Badge>);
    expect(screen.getByText("partially shipped")).toBeInTheDocument();
  });
  it("disables pagination at the edges", () => {
    const onPage = vi.fn();
    render(<Pagination page={1} perPage={10} total={25} onPage={onPage} />);
    expect(screen.getByRole("button", { name: "Previous" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    expect(onPage).toHaveBeenCalledWith(2);
  });
});

describe("Login", () => {
  beforeEach(() => { useAuth.setState({ me: null, loaded: true }); });
  it("validates the form before calling the API", async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
    render(<QueryClientProvider client={new QueryClient()}><MemoryRouter><Login /></MemoryRouter></QueryClientProvider>);
    fireEvent.click(screen.getByRole("button", { name: "Log in" }));
    expect(await screen.findByText("Enter a valid email")).toBeInTheDocument();
    expect(fetchMock).not.toHaveBeenCalled();
  });
  it("shows the server error when credentials are wrong", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(JSON.stringify({ error: { code: "forbidden", message: "Invalid email or password" } }), { status: 403 })));
    render(<QueryClientProvider client={new QueryClient()}><MemoryRouter><Login /></MemoryRouter></QueryClientProvider>);
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "a@b.com" } });
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "wrong" } });
    fireEvent.click(screen.getByRole("button", { name: "Log in" }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("Invalid email or password"));
  });
});
