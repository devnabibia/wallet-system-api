import { ValidationError, validateOrReject } from "class-validator";
import type { NextFunction, Request, Response } from "express";
import { HTTP_STATUS_BAD_REQUEST } from "../constants/status-codes";

interface IValidatorOptions { dto: object; }

function formatValidatorError(errors: ValidationError[]) {
  return errors.map((error) => ({
    field: error.property,
    messages: Object.values(error.constraints || {}),
  }));
}

export const validator = (options: IValidatorOptions) => {
  return async (req: Request, res: Response, next: NextFunction) => {
    try {
      if (!req.body || typeof req.body !== "object" || Array.isArray(req.body)) {
        return res.status(HTTP_STATUS_BAD_REQUEST).json({ message: "request body must be a JSON object" });
      }
      const dto = options.dto as Record<string, any>;
      for (const key of Object.keys(req.body)) dto[key] = req.body[key];
      await validateOrReject(dto, {
        validationError: { target: false, value: false },
        forbidUnknownValues: true,
        whitelist: true,
        forbidNonWhitelisted: true,
      });
      next();
    } catch (error) {
      if (Array.isArray(error)) return res.status(HTTP_STATUS_BAD_REQUEST).json({ errors: formatValidatorError(error as ValidationError[]) });
      return res.status(HTTP_STATUS_BAD_REQUEST).json({ message: "invalid request body" });
    }
  };
};
