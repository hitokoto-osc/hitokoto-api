// This module contains series utils  of sdk
import crypto from 'node:crypto'
import logging from '../../logger.ts'
import {
  RequestFailedException,
  ResponseValidationException,
} from './_sdk_exception.ts'
import type { ExceptionDetail } from './_sdk_exception.ts'
import type {
  NeteaseQuery,
  NeteaseResponse,
} from '../../extensions/netease_types.ts'

const md5 = (data: string) => {
  const buf = Buffer.from(data)
  const str = buf.toString('binary')
  return crypto.createHash('md5').update(str).digest('base64')
}

const neteasePicKey = (pictureId: string | number) => {
  const id = String(pictureId)
  const magic = '3go8&$8*3*3h0k(2)2'.split('')
  const songId = id
    .split('')
    .map((item, index) =>
      String.fromCharCode(
        item.charCodeAt(0) ^ magic[index % magic.length].charCodeAt(0),
      ),
    )
  return md5(songId.join('')).replace(/\//g, '_').replace(/\+/g, '-')
}

const checkResponseStatus = (response: NeteaseResponse | null | undefined) => {
  if (!response) {
    throw new RequestFailedException(
      '响应体不存在，未知错误',
      null,
      'ResponseBodyIsNull',
    )
  }
  if (response.status !== 200) {
    throw new RequestFailedException('请求上游状态码异常，操作失败。', {
      statusCode: response.status,
      responseBody: response.body,
    })
  }
}

const checkAPIResponseData = (data: { code?: number } | null | undefined) => {
  if (!data) {
    throw new ResponseValidationException(
      '上游接口返回包体为空，操作失败。',
      null,
      'ResponseNullErr',
    )
  }
  if (data.code !== 200) {
    throw new ResponseValidationException(
      '上游接口返回状态码非 200，操作失败。',
    )
  }
}

const APIRememberCaller = async <P extends unknown[]>(
  func: (...args: P) => Promise<any>,
  params: P,
) => {
  const body = await func(...params)
  checkAPIResponseData(body)
  return body
}

const SDKRequestGenerator = async (
  SDKFunc: (query: NeteaseQuery) => Promise<NeteaseResponse>,
  params: NeteaseQuery,
) => {
  const response = await SDKFunc(params)
  checkResponseStatus(response)
  return response.body
}

interface RecoverableError {
  type?: string
  detail?: ExceptionDetail | null
  statusCode?: number
  responseBody?: unknown
}

const recoverRequest = (caught: unknown) => {
  const err = caught as RecoverableError
  if (err.type && err.detail && err.detail.responseBody) {
    logging.logger.verbose('[ncm] SDK recover a error, detail:')
    logging.logger.verbose(JSON.stringify(err.detail))
    return err.detail.responseBody
  } else {
    throw new ResponseValidationException(
      '无法恢复上游请求信息',
      { statusCode: err.statusCode, responseBody: err.responseBody, err },
      'RecoverRequestFailed',
    )
  }
}

export {
  neteasePicKey,
  checkResponseStatus,
  checkAPIResponseData,
  APIRememberCaller,
  SDKRequestGenerator,
  recoverRequest,
}
