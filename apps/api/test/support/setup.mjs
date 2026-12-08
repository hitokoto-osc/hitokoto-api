import { expect } from 'vitest'
import matchers from 'jest-extended'

// toBeString(), toBeNumber(), toBeArray(), ...
expect.extend(matchers)
