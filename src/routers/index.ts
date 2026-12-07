import { Router } from "express";
import { error404Handler, exceptionFilter } from "../helpers/exception.helper";
import { authRouter } from "../routers/auth.router";
import { walletRouter } from "../routers/wallet.router";
import { mpesaRouter } from "../routers/mpesa.router";

export const rootRouter = Router();
rootRouter.use(authRouter);
rootRouter.use(walletRouter);
rootRouter.use(mpesaRouter);
rootRouter.use(exceptionFilter);
rootRouter.get("*", error404Handler());
