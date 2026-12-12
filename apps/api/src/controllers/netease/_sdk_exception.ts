export interface ExceptionDetail {
  statusCode?: number
  responseBody?: unknown
  [key: string]: unknown
}

export class RequestFailedException extends Error {
  detail: ExceptionDetail | null | undefined
  type: string

  constructor(
    message: string,
    detail?: ExceptionDetail | null,
    type = 'RequestStatusCodeNot200Err',
  ) {
    super(message)
    this.detail = detail
    this.type = type
  }
}

export class ResponseValidationException extends Error {
  detail: ExceptionDetail | null | undefined
  type: string

  constructor(
    message: string,
    detail?: ExceptionDetail | null,
    type = 'ResponseValidationErr',
  ) {
    super(message)
    this.detail = detail
    this.type = type
  }
}
