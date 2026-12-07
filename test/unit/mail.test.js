jest.mock('nodemailer')
jest.mock('../../src/logger', () => ({
  logger: { error: jest.fn(), verbose: jest.fn() },
}))
const connectWith = async (settings) => {
  jest.resetModules()
  const nc = require('nconf')
  nc.reset()
  nc.defaults({ mail: { host: 'smtp.example.com', ssl: true, ...settings } })
  const tp = { verify: jest.fn(async () => {}) }
  require('nodemailer').createTransport.mockReturnValue(tp)
  const mail = require('../../src/mail')
  await mail.connect()
  return require('nodemailer').createTransport.mock.calls[0][0]
}

describe('SMTP TLS verification', () => {
  it('verifies the server certificate by default', async () => {
    const cfg = await connectWith({})
    expect(cfg.tls.rejectUnauthorized).toBe(true)
  })

  it('only skips verification when mail.allow_invalid_cert is enabled', async () => {
    expect(
      (await connectWith({ allow_invalid_cert: true })).tls.rejectUnauthorized,
    ).toBe(false)
    expect(
      (await connectWith({ allow_invalid_cert: 'false' })).tls
        .rejectUnauthorized,
    ).toBe(true)
  })
})
