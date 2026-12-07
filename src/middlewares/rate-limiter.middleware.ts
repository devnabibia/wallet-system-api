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
