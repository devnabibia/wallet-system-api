import express from "express";
import { middlewareRouter } from "./middlewares";
import { rootRouter } from "./routers";

export const app = express();
app.disable("x-powered-by");
app.use(middlewareRouter);
app.get("/health", (_req, res) => res.status(200).json({ status: "ok", service: "wallet-system-api" }));
app.use("/api/", rootRouter);
