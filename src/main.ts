import { app } from "./app";
import { PORT } from "./constants/env-vars";

// Vercel's Express runtime imports the default export as the request handler.
// Keep the listener for local and container-based deployments only.
export default app;

if (!process.env.VERCEL) {
  app.listen(PORT, () => {
    console.info(`Starting app on port ${PORT}`);
  });
}
