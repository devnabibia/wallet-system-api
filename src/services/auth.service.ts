import type { JwtPayload } from "jsonwebtoken";
import { UserDao } from "../dao/user.dao";
import { HttpException } from "../exceptions/http.exception";
import { HashHelper } from "../helpers/hash.helper";
import { JwtHelper } from "../helpers/jwt.helper";
import type { ILogin, IRefreshToken, IRegister } from "../interface/user.interface";

export class AuthService {
  private readonly userDao = new UserDao();
  private readonly hashHelper = new HashHelper();
  private readonly jwtHelper = new JwtHelper();

  async login(dto: ILogin) {
    const email = dto.email.trim().toLowerCase();
    const user = await this.userDao.getBy({ field: "email", value: email });
    if (!user || !(await this.hashHelper.compare(user.password, dto.password))) {
      throw new HttpException(401, "invalid credentials");
    }
    return { tokens: await this.jwtHelper.generateTokens({ id: user.id }) };
  }

  async register(dto: IRegister) {
    const email = dto.email.trim().toLowerCase();
    const password = await this.hashHelper.hash(dto.password);
    const user = await this.userDao.create({ ...dto, email, password });
    return { tokens: await this.jwtHelper.generateTokens({ id: user.id }) };
  }

  async refreshToken(dto: IRefreshToken) {
    const payload = await this.jwtHelper.verifyRefreshToken(dto.token) as JwtPayload;
    if (!payload.id || typeof payload.id !== "string") throw new HttpException(401, "invalid refresh token");
    const user = await this.userDao.get({ id: payload.id });
    if (!user) throw new HttpException(401, "account no longer exists");
    return { tokens: await this.jwtHelper.generateTokens({ id: user.id }) };
  }
}
