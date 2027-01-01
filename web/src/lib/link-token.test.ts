import { expect, test } from 'vitest'
import { splitToken } from './link-token'

test('a link that signs in gives its token and keeps its page', () => {
  expect(splitToken('#/?token=abc')).toEqual({ token: 'abc', hash: '#/' })
  expect(splitToken('#/tickets/7?token=a%2Bb')).toEqual({ token: 'a+b', hash: '#/tickets/7' })
})

test('a plus in a token stays one', () => {
  expect(splitToken('#/?token=a+b/c==').token).toBe('a+b/c==')
})

test('the other parameters stay as they are written', () => {
  const link = splitToken('#/tickets?state=%22OPEN%22&token=abc&page=2')
  expect(link).toEqual({ token: 'abc', hash: '#/tickets?state=%22OPEN%22&page=2' })
})

test('a link without a token is left alone', () => {
  for (const hash of ['', '#/', '#/tickets/7', '#/tickets?state=%22OPEN%22', '#/a?my_token=x']) {
    expect(splitToken(hash)).toEqual({ token: null, hash })
  }
  expect(splitToken('#/?token=')).toEqual({ token: null, hash: '#/' })
})
