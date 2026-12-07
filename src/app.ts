import express from "express";
import { PrismaService } from "../prisma/prisma.service";
import { middlewareRouter } from "./middlewares";
import { rootRouter } from "./routers";

export const app = express();
const readinessPrisma = new PrismaService();

app.disable("x-powered-by");
app.use(middlewareRouter);

// Liveness: the process is responding.
app.get("/health", (_req, res) => res.status(200).json({ status: "ok", service: "wallet-system-api" }));

// Readiness: the process can reach PostgreSQL and serve wallet requests.
app.get("/ready", async (_req, res) => {
  try {
    await readinessPrisma.$queryRaw`SELECT 1`;
    return res.status(200).json({ status: "ready", database: "connected" });
  } catch {
    return res.status(503).json({ status: "not_ready", database: "unavailable" });
  }
});

app.use("/api/", rootRouter);
