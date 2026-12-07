import type { Request, Response } from "express";
import { MpesaService } from "../services/mpesa.service";

export class MpesaController {
  private readonly service = new MpesaService();
  initiate = async (req: Request, res: Response) => res.status(202).json(await this.service.initiate({ ...req.body, userId: req.user!.id! }));
  callback = async (req: Request, res: Response) => res.status(200).json(await this.service.callback(req.query.token, req.body));
  status = async (req: Request, res: Response) => res.status(200).json(await this.service.status(req.user!.id!, String(req.params.reference)));
}
