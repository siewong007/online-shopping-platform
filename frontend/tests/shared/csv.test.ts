import { describe, expect, test } from "bun:test";

import { escapeCsvCell } from "../../src/shared/csv";

describe("escapeCsvCell formula neutralization and RFC 4180 quoting", () => {
  test("prefixes dangerous leading characters even after ASCII whitespace", () => {
    expect(escapeCsvCell("=CMD|' /C calc'!A0")).toBe("\"'=CMD|' /C calc'!A0\"");
    expect(escapeCsvCell("+1+1")).toBe("\"'" + '+1+1"');
    expect(escapeCsvCell("-2+3")).toBe('"\'-2+3"');
    expect(escapeCsvCell("@SUM(A1:A2)")).toBe('"\'@SUM(A1:A2)"');
    expect(escapeCsvCell("\t=1+1")).toBe('"\'\t=1+1"');
    expect(escapeCsvCell(" =cmd|calc")).toBe('"\' =cmd|calc"');
    expect(escapeCsvCell("\r\n+evil")).toBe('"\'\r\n+evil"');
  });

  test("quotes commas, newlines, and doubles embedded quotes while quoting normal cells", () => {
    expect(escapeCsvCell("Standard Drill")).toBe('"Standard Drill"');
    expect(escapeCsvCell("Hardware, Tools")).toBe('"Hardware, Tools"');
    expect(escapeCsvCell('1/2" Chuck')).toBe('"1/2"" Chuck"');
    expect(escapeCsvCell("Line 1\nLine 2")).toBe('"Line 1\nLine 2"');
  });
});
