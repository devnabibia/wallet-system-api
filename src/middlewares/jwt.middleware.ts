import type { NextFunction, Request, Response } from "express";
import type { JwtPayload } from "jsonwebtoken";
import { HTTP_STATUS_UNAUTHORIZED } from "../constants/status-codes";
import { HttpException } from "../exceptions/http.exception";
import { JwtHelper } from "../helpers/jwt.helper";

export const jwtMiddleware = async (req: Request, res: Response, next: NextFunction) => {
  try {
    const [scheme, token] = (req.headers.authorization || "").split(" ");
    if (scheme !== "Bearer" || !token) throw new HttpException(HTTP_STATUS_UNAUTHORIZED, "valid bearer token is required");
    const payload = await new JwtHelper().verifyAccessToken(token) as JwtPayload;
    if (!payload.id || typeof payload.id !== "string") throw new HttpException(HTTP_STATUS_UNAUTHORIZED, "invalid access token");
    req.user = { id: payload.id };
    next();
  } catch (error: any) {
    next(error instanceof HttpException ? error : new HttpException(HTTP_STATUS_UNAUTHORIZED, "invalid or expired access token"));
  }
};
