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

      // Routers configure one DTO template at startup. Create a fresh instance
      // for every request so concurrent requests cannot overwrite each other's
      // values or retain fields from an earlier request.
      const dto = Object.create(Object.getPrototypeOf(options.dto)) as Record<string, unknown>;
      for (const [key, value] of Object.entries(req.body)) {
        Object.defineProperty(dto, key, {
          value,
          enumerable: true,
          configurable: true,
          writable: true,
        });
      }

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
