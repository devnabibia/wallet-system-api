import { IsEmail, IsJWT, IsNotEmpty, IsOptional, IsString, Matches, MinLength } from "class-validator";

export class LoginDto {
  @IsEmail()
  @IsNotEmpty()
  email: string;

  @IsNotEmpty()
  @IsString()
  password: string;
}

export class RegisterDto {
  @IsOptional()
  @IsString()
  firstName: string;

  @IsOptional()
  @IsString()
  lastName: string;

  @IsEmail()
  @IsNotEmpty()
  email: string;

  @IsString()
  @IsNotEmpty()
  @MinLength(8)
  @Matches(/^(?=.*[A-Z])(?=.*[a-z])(?=.*(?:\d|\W)).{8,}$/, {
    message: "password must be at least 8 characters and include uppercase, lowercase, and a digit or special character.",
  })
  password: string;
}

export class RefreshTokenDto {
  @IsNotEmpty()
  @IsJWT()
  token: string;
}
