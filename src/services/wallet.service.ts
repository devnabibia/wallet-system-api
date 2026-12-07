import * as crypto from "crypto";

import { Prisma, TransactionStatus, TransactionType } from "@prisma/client";
import { PrismaService } from "../../prisma/prisma.service";
import { HttpException } from "../exceptions/http.exception";
import { HashHelper } from "../helpers/hash.helper";
import type { ICreateWallet, IDepositWallet, IUpdateWallet, IWithdrawWallet } from "../interface/wallet.interface";

type TransferInput = { userId: string; recipientAddress: string; amount: number; passphrase: string };

export class WalletService {
  private readonly prisma = new PrismaService();
  private readonly hashHelper = new HashHelper();

  private generateReference(length = 16) {
    return crypto.randomBytes(length).toString("hex").toUpperCase();
  }

  private validateAmount(amount: number) {
    const cents = amount * 100;
    const roundedCents = Math.round(cents);
    // Allow tiny IEEE-754 representation noise, but never silently round a
    // caller-supplied amount that contains more than two decimal places.
    if (
      !Number.isFinite(amount) ||
      amount <= 0 ||
      !Number.isSafeInteger(roundedCents) ||
      Math.abs(cents - roundedCents) > 1e-8
    ) {
      throw new HttpException(400, "amount must be a positive number with up to two decimal places");
    }
    return roundedCents / 100;
  }

  private async balanceFor(tx: Prisma.TransactionClient | PrismaService, walletId: string) {
    const [credits, debits] = await Promise.all([
      tx.transaction.aggregate({ _sum: { amount: true }, where: { walletId, status: TransactionStatus.SUCCESSFUL, type: TransactionType.CREDIT } }),
      tx.transaction.aggregate({ _sum: { amount: true }, where: { walletId, status: TransactionStatus.SUCCESSFUL, type: TransactionType.DEBIT } }),
    ]);
    return Number(credits._sum.amount || 0) - Number(debits._sum.amount || 0);
  }

  async create(dto: Omit<ICreateWallet, "address">) {
    if (!dto.passphrase || dto.passphrase.length < 8) throw new HttpException(400, "wallet passphrase must be at least 8 characters");
    const passphrase = await this.hashHelper.hash(dto.passphrase);
    try {
      const wallet = await this.prisma.wallet.create({
        data: { userId: dto.userId, passphrase, address: this.generateReference(5) },
        select: { id: true, createdAt: true, updatedAt: true, userId: true, address: true },
      });
      return wallet;
    } catch (error: any) {
      if (error instanceof Prisma.PrismaClientKnownRequestError && error.code === "P2002") throw new HttpException(409, "wallet already exists");
      throw error;
    }
  }

  async get(dto: { userId: string }) {
    const wallet = await this.prisma.wallet.findFirst({
      where: { userId: dto.userId, deletedAt: null },
      select: { id: true, createdAt: true, updatedAt: true, userId: true, address: true },
    });
    if (!wallet) throw new HttpException(404, "wallet not found");
    return { ...wallet, balance: await this.balanceFor(this.prisma, wallet.id), currency: "KES" };
  }

  async update(dto: Pick<IUpdateWallet, "passphrase"> & { userId: string }) {
    if (!dto.passphrase || dto.passphrase.length < 8) throw new HttpException(400, "wallet passphrase must be at least 8 characters");
    const wallet = await this.prisma.wallet.findFirst({ where: { userId: dto.userId, deletedAt: null } });
    if (!wallet) throw new HttpException(404, "wallet not found");
    const passphrase = await this.hashHelper.hash(dto.passphrase);
    return this.prisma.wallet.update({
      where: { id: wallet.id },
      data: { passphrase },
      select: { id: true, updatedAt: true, address: true },
    });
  }

  async delete(dto: { userId: string }) {
    const wallet = await this.prisma.wallet.findFirst({ where: { userId: dto.userId, deletedAt: null } });
    if (!wallet) throw new HttpException(404, "wallet not found");
    const balance = await this.balanceFor(this.prisma, wallet.id);
    if (balance !== 0) throw new HttpException(409, "wallet must have a zero balance before it can be closed");
    await this.prisma.wallet.update({ where: { id: wallet.id }, data: { deletedAt: new Date() } });
  }

  // Manual credits are retained for compatibility. Production deposits should be created only
  // by a verified payment-provider webhook, never directly from an untrusted client.
  async deposit(dto: IDepositWallet) {
    const amount = this.validateAmount(dto.amount);
    if (process.env.ALLOW_MANUAL_DEPOSITS !== "true") throw new HttpException(403, "manual deposits are disabled; use a verified payment provider");
    const wallet = await this.prisma.wallet.findFirst({ where: { userId: dto.userId, deletedAt: null } });
    if (!wallet) throw new HttpException(404, "wallet not found");
    const reference = this.generateReference();
    await this.prisma.transaction.create({ data: { walletId: wallet.id, reference, amount, type: TransactionType.CREDIT, status: TransactionStatus.SUCCESSFUL } });
    return { reference, balance: await this.balanceFor(this.prisma, wallet.id) };
  }

  async withdraw(dto: IWithdrawWallet) {
    const amount = this.validateAmount(dto.amount);
    const wallet = await this.prisma.wallet.findFirst({ where: { userId: dto.userId, deletedAt: null } });
    if (!wallet) throw new HttpException(404, "wallet not found");
    if (!(await this.hashHelper.compare(wallet.passphrase, dto.passphrase))) throw new HttpException(403, "passphrase is incorrect");
    const reference = this.generateReference();
    try {
      const balance = await this.prisma.$transaction(async (tx) => {
        const available = await this.balanceFor(tx, wallet.id);
        if (amount > available) throw new HttpException(409, "insufficient balance");
        await tx.transaction.create({ data: { walletId: wallet.id, reference, amount, type: TransactionType.DEBIT, status: TransactionStatus.SUCCESSFUL } });
        return available - amount;
      }, { isolationLevel: Prisma.TransactionIsolationLevel.Serializable });
      return { reference, balance };
    } catch (error: any) {
      if (error instanceof Prisma.PrismaClientKnownRequestError && error.code === "P2034") throw new HttpException(409, "wallet changed during withdrawal; please retry");
      throw error;
    }
  }

  async transfer(dto: TransferInput) {
    const amount = this.validateAmount(dto.amount);
    const sender = await this.prisma.wallet.findFirst({ where: { userId: dto.userId, deletedAt: null } });
    if (!sender) throw new HttpException(404, "sender wallet not found");
    if (!(await this.hashHelper.compare(sender.passphrase, dto.passphrase))) throw new HttpException(403, "passphrase is incorrect");
    const recipient = await this.prisma.wallet.findFirst({ where: { address: dto.recipientAddress, deletedAt: null } });
    if (!recipient) throw new HttpException(404, "recipient wallet not found");
    if (sender.id === recipient.id) throw new HttpException(400, "cannot transfer to the same wallet");
    const reference = this.generateReference();
    try {
      const result = await this.prisma.$transaction(async (tx) => {
        const available = await this.balanceFor(tx, sender.id);
        if (amount > available) throw new HttpException(409, "insufficient balance");
        await tx.transaction.createMany({ data: [
          { walletId: sender.id, reference, amount, type: TransactionType.DEBIT, status: TransactionStatus.SUCCESSFUL },
          { walletId: recipient.id, reference, amount, type: TransactionType.CREDIT, status: TransactionStatus.SUCCESSFUL },
        ] });
        return { senderBalance: available - amount, recipientBalance: (await this.balanceFor(tx, recipient.id)) + amount };
      }, { isolationLevel: Prisma.TransactionIsolationLevel.Serializable });
      return { reference, amount, currency: "KES", ...result, status: "SUCCESSFUL" };
    } catch (error: any) {
      if (error instanceof Prisma.PrismaClientKnownRequestError && error.code === "P2034") throw new HttpException(409, "wallet changed during transfer; please retry");
      throw error;
    }
  }

  async transactions(dto: { userId: string; page?: number; limit?: number }) {
    const wallet = await this.prisma.wallet.findFirst({ where: { userId: dto.userId, deletedAt: null }, select: { id: true } });
    if (!wallet) throw new HttpException(404, "wallet not found");
    const page = Math.max(1, Math.floor(dto.page || 1));
    const limit = Math.min(100, Math.max(1, Math.floor(dto.limit || 20)));
    const [items, total] = await this.prisma.$transaction([
      this.prisma.transaction.findMany({ where: { walletId: wallet.id }, orderBy: { createdAt: "desc" }, skip: (page - 1) * limit, take: limit, select: { id: true, createdAt: true, amount: true, reference: true, type: true, status: true } }),
      this.prisma.transaction.count({ where: { walletId: wallet.id } }),
    ]);
    return { items, pagination: { page, limit, total, pages: Math.ceil(total / limit) } };
  }
}
