import { rateLimit } from "express-rate-limit";

// Broad protection for API traffic.
export const rateLimiter = rateLimit({
  windowMs: 15 * 60 * 1000,
  limit: 100,
  standardHeaders: "draft-7",
  legacyHeaders: false,
});

// Authentication endpoints need a tighter limit to slow credential stuffing
// and automated account creation. Use a shared external store when scaling
// beyond a single application instance.
export const authRateLimiter = rateLimit({
  windowMs: 15 * 60 * 1000,
  limit: 10,
  standardHeaders: "draft-7",
  legacyHeaders: false,
  message: { message: "Too many authentication attempts. Please try again later." },
});

// STK requests can trigger a real customer payment prompt and provider costs.
// Keep this stricter than the general API limit; use a shared store when the
// API runs more than one instance.
export const mpesaStkRateLimiter = rateLimit({
  windowMs: 15 * 60 * 1000,
  limit: 5,
  standardHeaders: "draft-7",
  legacyHeaders: false,
  message: { message: "Too many M-Pesa payment requests. Please try again later." },
});

export const walletMutationRateLimiter = rateLimit({
  windowMs: 15 * 60 * 1000,
  limit: 20,
  standardHeaders: "draft-7",
  legacyHeaders: false,
  message: { message: "Too many wallet operations. Please try again later." },
});
