FROM oven/bun:1.1.38

WORKDIR /app
COPY package.json bun.lockb ./
RUN bun install --frozen-lockfile
COPY prisma ./prisma
COPY src ./src
COPY tsconfig.json ./
RUN bunx prisma generate
RUN bun run build

ENV NODE_ENV=production
EXPOSE 3000
CMD ["sh", "-c", "bunx prisma migrate deploy && bun run start"]
