import { expect, test } from "bun:test";
import { IsString, MinLength } from "class-validator";
import type { Request, Response } from "express";
import { validator } from "../src/helpers/validator.helper";

class ExampleDto {
  @IsString()
  @MinLength(2)
  name!: string;

  @IsString()
  note?: string;
}

test("validator does not mutate or reuse its shared DTO template", async () => {
  const template = new ExampleDto();
  const middleware = validator({ dto: template });
  let nextCalled = false;
  const req = { body: { name: "Ada", note: "first request" } } as Request;
  const res = {
    status() { return this; },
    json() { return this; },
  } as unknown as Response;

  await middleware(req, res, (() => { nextCalled = true; }) as any);

  expect(nextCalled).toBe(true);
  expect(Object.keys(template)).toHaveLength(0);
});

test("validator rejects unknown request properties", async () => {
  const middleware = validator({ dto: new ExampleDto() });
  let statusCode = 0;
  const req = { body: { name: "Ada", admin: true } } as Request;
  const res = {
    status(code: number) { statusCode = code; return this; },
    json() { return this; },
  } as unknown as Response;

  await middleware(req, res, (() => { throw new Error("next should not be called"); }) as any);
  expect(statusCode).toBe(400);
});
