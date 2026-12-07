import type { Request, Response } from "express";
import { HTTP_STATUS_CREATED, HTTP_STATUS_OK } from "../constants/status-codes";
import type { ILogin, IRefreshToken, IRegister } from "../interface/user.interface";
import { AuthService } from "../services/auth.service";

export class AuthController {
  private readonly userService = new AuthService();

  login = async (req: Request, res: Response) => {
    res.status(HTTP_STATUS_OK).json(await this.userService.login(req.body as ILogin));
  };

  register = async (req: Request, res: Response) => {
    res.status(HTTP_STATUS_CREATED).json(await this.userService.register(req.body as IRegister));
  };

  refreshToken = async (req: Request, res: Response) => {
    res.status(HTTP_STATUS_OK).json(await this.userService.refreshToken(req.body as IRefreshToken));
  };
}
