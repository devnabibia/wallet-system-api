import type { Request, Response } from "express";
import { HTTP_STATUS_ACCEPTED, HTTP_STATUS_CREATED, HTTP_STATUS_NO_CONTENT, HTTP_STATUS_OK } from "../constants/status-codes";
import type { ICreateWallet, IDepositWallet, IUpdateWallet, IWithdrawWallet } from "../interface/wallet.interface";
import { WalletService } from "../services/wallet.service";

export class WalletController {
  private readonly walletService = new WalletService();

  create = async (req: Request, res: Response) => {
    const dto = req.body as Omit<ICreateWallet, "userId" | "address">;
    res.status(HTTP_STATUS_CREATED).json(await this.walletService.create({ ...dto, userId: req.user.id as string }));
  };

  get = async (req: Request, res: Response) => {
    res.status(HTTP_STATUS_OK).json(await this.walletService.get({ userId: req.user.id as string }));
  };

  update = async (req: Request, res: Response) => {
    const dto = req.body as Pick<IUpdateWallet, "passphrase">;
    res.status(HTTP_STATUS_ACCEPTED).json(await this.walletService.update({ ...dto, userId: req.user.id as string }));
  };

  delete = async (req: Request, res: Response) => {
    await this.walletService.delete({ userId: req.user.id as string });
    res.status(HTTP_STATUS_NO_CONTENT).send();
  };

  deposit = async (req: Request, res: Response) => {
    const dto = req.body as Omit<IDepositWallet, "userId">;
    res.status(HTTP_STATUS_CREATED).json(await this.walletService.deposit({ ...dto, userId: req.user.id as string }));
  };

  withdraw = async (req: Request, res: Response) => {
    const dto = req.body as Omit<IWithdrawWallet, "userId">;
    res.status(HTTP_STATUS_CREATED).json(await this.walletService.withdraw({ ...dto, userId: req.user.id as string }));
  };

  transfer = async (req: Request, res: Response) => {
    res.status(HTTP_STATUS_CREATED).json(await this.walletService.transfer({ ...req.body, userId: req.user.id as string }));
  };

  transactions = async (req: Request, res: Response) => {
    res.status(HTTP_STATUS_OK).json(await this.walletService.transactions({
      userId: req.user.id as string,
      page: Number(req.query.page || 1),
      limit: Number(req.query.limit || 20),
    }));
  };
}
