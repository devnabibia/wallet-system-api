import fs from "fs";
import morgan from "morgan";
import { NODE_ENV } from "../constants/env-vars";

// Daraja callback URLs carry a shared secret in the query string. Never write
// query parameters (which may contain credentials) to application access logs.
morgan.token("safe-url", (req) => (req as any).originalUrl?.split("?")[0] || "/");

export const logger = (() => {
  const format = ':method :safe-url :status :res[content-length] - :response-time ms';
  if (NODE_ENV === "production") {
    return morgan(format, { stream: fs.createWriteStream("./access.log", { flags: "a" }) });
  }
  return morgan(format);
})();
