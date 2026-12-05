import { describe, expect, it } from "vitest";
import { num, peso, slugify, titleCase } from "@/lib/utils";
import { qs } from "@/lib/api";

describe("utils", () => {
  it("formats pesos with exact two decimals", () => {
    expect(peso("1234.5")).toContain("1,234.50");
    expect(peso(null)).toContain("0.00");
  });
  it("parses numbers that arrive as strings", () => {
    expect(num("450.00")).toBe(450);
    expect(num(undefined)).toBe(0);
  });
  it("makes safe store links", () => {
    expect(slugify("  Juan's Gadget Shop!! ")).toBe("juan-s-gadget-shop");
  });
  it("title-cases statuses", () => {
    expect(titleCase("partially_shipped")).toBe("Partially Shipped");
  });
  it("builds query strings without empty values", () => {
    expect(qs({ page: 2, q: "", status: "paid", x: undefined })).toBe("?page=2&status=paid");
    expect(qs({})).toBe("");
  });
});
