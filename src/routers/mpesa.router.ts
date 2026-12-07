import { Router } from "express";
import { MpesaController } from "../controllers/mpesa.controller";
import { exceptionEscalator } from "../helpers/exception.helper";
import { validator } from "../helpers/validator.helper";
import { jwtMiddleware } from "../middlewares/jwt.middleware";
import { mpesaStkRateLimiter } from "../middlewares/rate-limiter.middleware";
import { MpesaStkPushDto } from "../dto/mpesa.dto";

export const mpesaRouter = Router();
const controller = new MpesaController();
mpesaRouter.post("/mpesa/callback/", exceptionEscalator(controller.callback));
mpesaRouter.use(jwtMiddleware);
mpesaRouter.post(
  "/mpesa/stk-push/",
  mpesaStkRateLimiter,
  validator({ dto: new MpesaStkPushDto() }),
  exceptionEscalator(controller.initiate),
);
mpesaRouter.get("/mpesa/payments/:reference/", exceptionEscalator(controller.status));
