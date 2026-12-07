import { IsNotEmpty, IsNumber, IsOptional, IsString, Min, MinLength } from "class-validator";

export class CreateWalletDto {
  @IsString()
  @MinLength(8)
  passphrase: string;
}

export class UpdateWalletDto {
  @IsNotEmpty()
  @IsString()
  @MinLength(8)
  passphrase: string;
}

export class DepositWalletDto {
  @IsNumber({ maxDecimalPlaces: 2 })
  @Min(0.01)
  amount: number;
}

export class WithdrawWalletDto {
  @IsNumber({ maxDecimalPlaces: 2 })
  @Min(0.01)
  amount: number;

  @IsNotEmpty()
  passphrase: string;
}

export class TransferWalletDto {
  @IsString()
  @IsNotEmpty()
  recipientAddress: string;

  @IsNumber({ maxDecimalPlaces: 2 })
  @Min(0.01)
  amount: number;

  @IsString()
  @IsNotEmpty()
  passphrase: string;
}
