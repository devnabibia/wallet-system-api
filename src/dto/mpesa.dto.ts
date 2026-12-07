import { IsInt, IsString, Matches, Max, Min } from "class-validator";

export class MpesaStkPushDto {
  @IsString()
  @Matches(/^(?:254|0|\+254)[17]\d{8}$/)
  phoneNumber: string;

  @IsInt()
  @Min(1)
  @Max(250000)
  amount: number;
}
